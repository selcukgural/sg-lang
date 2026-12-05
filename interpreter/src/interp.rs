//! Runs the tree directly.
//!
//! The checker has already verified names and types, so nothing here reports an `error`.
//! What remains are the data-dependent failures, reported as `panic`: overflow, division by
//! zero, a cast that does not fit, `assert`, `panic`, and running out of stack.
//!
//! Values live in cells. A variable and a struct field are cells; `T*` owns a cell on the
//! heap; `read x` and `ref x` point at the cell of `x`. A value that was moved is shared
//! between the old and the new owner here, which cannot be observed because the checker
//! rejects any use of the old one.

use std::cell::{Cell as Flag, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::{BufRead, Read, Write};
use std::rc::Rc;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::ast::*;
use crate::diag::{Diag, Span};
use crate::check::float_fits;
use crate::raw::{self, RawPtr};
use crate::sys::{clock, command_of, processor_count, local_offset, copy_new, ended_as, entropy, executable, make_temp, remove_all, remove_file, rename_new, wait_unreaped};
use crate::types::{FloatTy, IntTy, TextIter, Ty};

type Cell = Rc<RefCell<Value>>;

/// What the items of a store of bytes are: numbers, truths or characters, each lying in the
/// bytes as it lies in raw memory.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Int(IntTy),
    Float(FloatTy),
    Bool,
    Char,
}

impl Kind {
    fn of(ty: &Ty) -> Option<Kind> {
        match ty {
            Ty::Int(int) => Some(Kind::Int(*int)),
            Ty::Float(float) => Some(Kind::Float(*float)),
            Ty::Bool => Some(Kind::Bool),
            Ty::Char => Some(Kind::Char),
            _ => None,
        }
    }

    fn of_value(value: &Value) -> Option<Kind> {
        match value {
            Value::Int(int, _) => Some(Kind::Int(*int)),
            Value::Float(float, _) => Some(Kind::Float(*float)),
            Value::Bool(_) => Some(Kind::Bool),
            Value::Char(_) => Some(Kind::Char),
            _ => None,
        }
    }

    /// How many bytes an item takes.
    fn size(self) -> usize {
        match self {
            Kind::Int(int) => (int.bits() / 8) as usize,
            Kind::Float(FloatTy::Float) | Kind::Char => 4,
            Kind::Float(FloatTy::Double) => 8,
            Kind::Bool => 1,
        }
    }

    /// The item whose bytes these are.
    fn read(self, bytes: &[u8]) -> Value {
        let bytes = &bytes[..self.size()];
        let at = bytes.as_ptr();
        // SAFETY: `bytes` holds the bytes of an item of this kind, which `write` wrote there.
        unsafe {
            match self {
                Kind::Int(int) => Value::Int(int, raw::read_int(at as usize, int)),
                Kind::Float(FloatTy::Float) => Value::Float(FloatTy::Float, float_from_bits(at.cast::<u32>().read_unaligned())),
                Kind::Float(FloatTy::Double) => Value::Float(FloatTy::Double, at.cast::<f64>().read_unaligned()),
                Kind::Bool => Value::Bool(at.read() != 0),
                Kind::Char => Value::Char(char::from_u32_unchecked(at.cast::<u32>().read_unaligned())),
            }
        }
    }

    /// Writes an item over these bytes. `false`, with nothing written, for a value that is not
    /// of this kind or that would not be read back as it is: such a value is kept in a cell.
    fn write(self, value: &Value, bytes: &mut [u8]) -> bool {
        let bytes = &mut bytes[..self.size()];
        let at = bytes.as_mut_ptr();
        // SAFETY: `bytes` has room for an item of this kind.
        unsafe {
            match (self, value) {
                (Kind::Int(int), Value::Int(of, number)) if int == *of && int.fits(*number) => raw::write_int(at as usize, int, *number),
                (Kind::Float(FloatTy::Float), Value::Float(FloatTy::Float, number)) if float_from_bits(float_to_bits(*number)).to_bits() == number.to_bits() => {
                    at.cast::<u32>().write_unaligned(float_to_bits(*number));
                }
                (Kind::Float(FloatTy::Double), Value::Float(FloatTy::Double, number)) => at.cast::<f64>().write_unaligned(*number),
                (Kind::Bool, Value::Bool(truth)) => at.write(u8::from(*truth)),
                (Kind::Char, Value::Char(found)) => at.cast::<u32>().write_unaligned(*found as u32),
                _ => return false,
            }
        }
        true
    }
}

/// How a store keeps its items.
#[derive(Debug)]
enum Kept {
    /// A cell for each item.
    Cells(Vec<Cell>),
    /// The items as their bytes, one after the other (choices 2658 and 2659).
    Bytes(Kind, Vec<u8>),
    /// A slice of a store of bytes: the items from the first place to the second of that
    /// store, read and written where they lie. The store is never a part itself.
    Part(Rc<Items>, usize, usize),
}

/// The items of a list, an array or a slice: a cell for each, or the bytes of numbers, truths
/// and characters. What needs a cell for each item asks for the cells by name (`cells`,
/// `cells_mut`, `taken`), and a store of bytes is then made into cells where it lies, for
/// every place that holds it; nothing else makes it cells but a value of another kind written
/// into it. So a place that knows nothing of bytes gives the right answer, and every place
/// that costs a store its bytes is found by looking for those names.
#[derive(Debug)]
pub struct Items {
    kept: RefCell<Kept>,
}

impl Default for Items {
    fn default() -> Items {
        Items { kept: RefCell::new(Kept::Cells(Vec::new())) }
    }
}

/// How items are kept: 0 not yet asked, 1 numbers, truths and characters as their bytes, 2 a
/// cell for each item.
static ITEMS_AS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether numbers, truths and characters are kept as their bytes. `SG_ITEMS=cells` keeps a
/// cell for each, as every other item has: the tests run every program both ways and ask
/// for the same answers (choice 2662).
fn keeps_bytes() -> bool {
    use std::sync::atomic::Ordering;
    match ITEMS_AS.load(Ordering::Relaxed) {
        0 => {
            let cells = std::env::var_os("SG_ITEMS").is_some_and(|how| how == "cells");
            ITEMS_AS.store(if cells { 2 } else { 1 }, Ordering::Relaxed);
            !cells
        }
        how => how == 1,
    }
}

/// Keeps the items of every list made from now on as their bytes or as cells, whatever
/// `SG_ITEMS` says: for the tests, which run the programs both ways in one process.
#[doc(hidden)]
pub fn keep_items_as_bytes(bytes: bool) {
    ITEMS_AS.store(if bytes { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
}

impl Items {
    fn of(cells: Vec<Cell>) -> Rc<Items> {
        Rc::new(Items { kept: RefCell::new(Kept::Cells(cells)) })
    }

    /// A store of these bytes, which are items of `kind`.
    fn of_bytes(kind: Kind, bytes: Vec<u8>) -> Rc<Items> {
        let items = Items { kept: RefCell::new(Kept::Bytes(kind, bytes)) };
        if !keeps_bytes() {
            items.open();
        }
        Rc::new(items)
    }

    /// A store of these values: their bytes when they are all of one kind that is kept so,
    /// else a cell for each.
    fn of_values(values: Vec<Value>) -> Rc<Items> {
        if let Some(kind) = values.first().and_then(Kind::of_value).filter(|_| keeps_bytes()) {
            let size = kind.size();
            let mut bytes = vec![0u8; values.len() * size];
            if values.iter().zip(bytes.chunks_exact_mut(size)).all(|(value, room)| kind.write(value, room)) {
                return Items::of_bytes(kind, bytes);
            }
        }
        Items::of(values.into_iter().map(cell).collect())
    }

    /// A store with no items, which are of type `item`, and room for `room` of them; `None`
    /// when there is no memory for the room.
    fn empty(item: &Ty, room: usize) -> Option<Rc<Items>> {
        match Kind::of(item).filter(|_| keeps_bytes()) {
            Some(kind) => {
                let mut bytes = Vec::new();
                bytes.try_reserve_exact(room.checked_mul(kind.size())?).ok()?;
                Some(Items::of_bytes(kind, bytes))
            }
            None => {
                let mut cells: Vec<Cell> = Vec::new();
                cells.try_reserve_exact(room).ok()?;
                Some(Items::of(cells))
            }
        }
    }

    /// A store of `count` items that are each `value`, as its bytes; `None` when the value is
    /// not kept as bytes, and `Some(None)` when there is no memory for them.
    fn filled(value: &Value, count: usize) -> Option<Option<Rc<Items>>> {
        let kind = Kind::of_value(value).filter(|_| keeps_bytes())?;
        let size = kind.size();
        let mut item = [0u8; 8];
        if !kind.write(value, &mut item) {
            return None;
        }
        let item = &item[..size];
        let Some(length) = count.checked_mul(size) else { return Some(None) };
        let mut bytes: Vec<u8> = Vec::new();
        if bytes.try_reserve_exact(length).is_err() {
            return Some(None);
        }
        match item.iter().all(|byte| *byte == item[0]) {
            true => bytes.resize(length, item[0]),
            false => {
                for _ in 0..count {
                    bytes.extend_from_slice(item);
                }
            }
        }
        Some(Some(Items::of_bytes(kind, bytes)))
    }

    /// Makes a store of bytes cells, where it lies: every place that holds it finds the cells.
    /// A part of a store gets the cells of that store, which is made cells with it.
    fn open(&self) {
        if matches!(*self.kept.borrow(), Kept::Cells(_)) {
            return;
        }
        let mut kept = self.kept.borrow_mut();
        let cells = match &*kept {
            Kept::Cells(_) => return,
            Kept::Bytes(kind, bytes) => bytes.chunks_exact(kind.size()).map(|item| cell(kind.read(item))).collect(),
            Kept::Part(store, from, to) => store.cells()[*from..*to].to_vec(),
        };
        *kept = Kept::Cells(cells);
    }

    /// A cell for each item, to read them or to change what one holds.
    pub(crate) fn cells(&self) -> std::cell::Ref<'_, Vec<Cell>> {
        self.open();
        std::cell::Ref::map(self.kept.borrow(), |kept| match kept {
            Kept::Cells(cells) => cells,
            _ => unreachable!("opened above"),
        })
    }

    /// The cells, to add to them, take from them or put them in another order.
    fn cells_mut(&self) -> std::cell::RefMut<'_, Vec<Cell>> {
        self.open();
        std::cell::RefMut::map(self.kept.borrow_mut(), |kept| match kept {
            Kept::Cells(cells) => cells,
            _ => unreachable!("opened above"),
        })
    }

    /// The cells of items no other place holds, or the same cells listed again.
    fn taken(items: Rc<Items>) -> Vec<Cell> {
        items.open();
        match Rc::try_unwrap(items) {
            Ok(only) => match only.kept.into_inner() {
                Kept::Cells(cells) => cells,
                _ => unreachable!("opened above"),
            },
            Err(held) => held.cells().clone(),
        }
    }

    /// The cells whose values `let_go` takes apart; a store of bytes holds nothing to let go.
    fn held(self) -> Vec<Cell> {
        match self.kept.into_inner() {
            Kept::Cells(cells) => cells,
            Kept::Bytes(..) | Kept::Part(..) => Vec::new(),
        }
    }

    fn len(&self) -> usize {
        match &*self.kept.borrow() {
            Kept::Cells(cells) => cells.len(),
            Kept::Bytes(kind, bytes) => bytes.len() / kind.size(),
            Kept::Part(_, from, to) => to - from,
        }
    }

    /// Whether the items are kept as their bytes, here or in the store this is a part of.
    fn is_bytes(&self) -> bool {
        match &*self.kept.borrow() {
            Kept::Cells(_) => false,
            Kept::Bytes(..) => true,
            Kept::Part(store, ..) => matches!(*store.kept.borrow(), Kept::Bytes(..)),
        }
    }

    /// What is done with the bytes of the items and their kind; `None` for cells.
    fn bytes<R>(&self, with: impl FnOnce(Kind, &[u8]) -> R) -> Option<R> {
        match &*self.kept.borrow() {
            Kept::Cells(_) => None,
            Kept::Bytes(kind, bytes) => Some(with(*kind, bytes)),
            // The store is never a part itself.
            Kept::Part(store, from, to) => match &*store.kept.borrow() {
                Kept::Bytes(kind, bytes) => Some(with(*kind, &bytes[from * kind.size()..to * kind.size()])),
                _ => None,
            },
        }
    }

    /// As `bytes`, to write into them.
    fn bytes_mut<R>(&self, with: impl FnOnce(Kind, &mut [u8]) -> R) -> Option<R> {
        match &mut *self.kept.borrow_mut() {
            Kept::Cells(_) => None,
            Kept::Bytes(kind, bytes) => Some(with(*kind, bytes)),
            Kept::Part(store, from, to) => match &mut *store.kept.borrow_mut() {
                Kept::Bytes(kind, bytes) => Some(with(*kind, &mut bytes[*from * kind.size()..*to * kind.size()])),
                _ => None,
            },
        }
    }

    /// Writes `given`, the bytes of items of `kind`, over the first items, of a store of bytes
    /// of that kind that holds at least as many. `false`, with nothing written, for any other:
    /// the store was changed while C held the copy (a function given to C as `export` can).
    fn put_items(&self, kind: Kind, given: &[u8]) -> bool {
        let into = |of: Kind, bytes: &mut [u8], from: usize| match of == kind && bytes.len() >= from + given.len() {
            true => {
                bytes[from..from + given.len()].copy_from_slice(given);
                true
            }
            false => false,
        };
        match &mut *self.kept.borrow_mut() {
            Kept::Bytes(of, bytes) => into(*of, bytes, 0),
            Kept::Part(store, from, _) => match &mut *store.kept.borrow_mut() {
                Kept::Bytes(of, bytes) => into(*of, bytes, *from * kind.size()),
                _ => false,
            },
            Kept::Cells(_) => false,
        }
    }

    /// How many of the items are there now: a part of a store that has fewer items than when
    /// the part was taken has those it still reaches.
    fn there(&self) -> usize {
        match &*self.kept.borrow() {
            Kept::Part(store, from, to) => store.len().saturating_sub(*from).min(to - from),
            _ => self.len(),
        }
    }

    /// The item at `at` as it is now; `None` past the last.
    fn get(&self, at: usize) -> Option<Value> {
        match &*self.kept.borrow() {
            Kept::Cells(cells) => cells.get(at).map(|item| item.borrow().clone()),
            Kept::Bytes(kind, bytes) => {
                let size = kind.size();
                bytes.get(at.checked_mul(size)?..).filter(|rest| rest.len() >= size).map(|rest| kind.read(rest))
            }
            Kept::Part(store, from, to) => match at < to - from {
                true => store.get(from + at),
                false => None,
            },
        }
    }

    /// Every item, of a store of bytes; empty for cells.
    fn values(&self) -> Vec<Value> {
        self.bytes(|kind, bytes| bytes.chunks_exact(kind.size()).map(|item| kind.read(item)).collect()).unwrap_or_default()
    }

    /// Writes `value` over the item at `at`, which is there, of a store of bytes. Gives the
    /// value back when it is not written: the store is cells, or the value is not of its
    /// kind, and the store is made cells for it.
    fn put(&self, at: usize, value: Value) -> Option<Value> {
        let written = self.bytes_mut(|kind, bytes| {
            let size = kind.size();
            kind.write(&value, &mut bytes[at * size..(at + 1) * size])
        });
        match written {
            Some(true) => None,
            Some(false) => {
                self.open();
                Some(value)
            }
            None => Some(value),
        }
    }

    /// Writes `value` over the item at `at`, which is there, whatever the store keeps.
    fn set(&self, at: usize, value: Value) {
        if let Some(value) = self.put(at, value) {
            *self.cells()[at].borrow_mut() = value;
        }
    }

    /// Adds an item after the last, of a list.
    fn push(&self, value: Value) {
        if let Kept::Bytes(kind, bytes) = &mut *self.kept.borrow_mut() {
            let (size, length) = (kind.size(), bytes.len());
            bytes.resize(length + size, 0);
            if kind.write(&value, &mut bytes[length..]) {
                return;
            }
            bytes.truncate(length);
        }
        self.cells_mut().push(cell(value));
    }

    /// Takes the last item out, of a list.
    fn pop(&self) -> Option<Value> {
        if let Kept::Bytes(kind, bytes) = &mut *self.kept.borrow_mut() {
            let rest = bytes.len().checked_sub(kind.size())?;
            let last = kind.read(&bytes[rest..]);
            bytes.truncate(rest);
            return Some(last);
        }
        let last = self.cells_mut().pop();
        last.map(|item| item.borrow().clone())
    }

    /// Takes every item out, of a list.
    fn clear(&self) {
        if let Kept::Bytes(_, bytes) = &mut *self.kept.borrow_mut() {
            bytes.clear();
            return;
        }
        self.cells_mut().clear();
    }

    /// Puts the items of a list in the order from the last to the first.
    fn reverse(&self) {
        let turned = self.bytes_mut(|kind, bytes| {
            let size = kind.size();
            let count = bytes.len() / size;
            for at in 0..count / 2 {
                let (front, back) = bytes.split_at_mut((count - 1 - at) * size);
                front[at * size..(at + 1) * size].swap_with_slice(&mut back[..size]);
            }
        });
        if turned.is_none() {
            self.cells_mut().reverse();
        }
    }

    /// Puts the items of a store of bytes in order, smallest first: integers, truths and
    /// characters, whose order is that of their numbers. `false`, with nothing done, for cells
    /// and for `float` and `double`, whose order the interpreter takes item by item.
    fn sort_bytes(&self) -> bool {
        self.bytes_mut(|kind, bytes| {
            if matches!(kind, Kind::Float(_)) {
                return false;
            }
            let size = kind.size();
            let mut numbers: Vec<i128> = bytes.chunks_exact(size).map(|item| match kind.read(item) {
                Value::Int(_, number) => number,
                Value::Bool(truth) => i128::from(truth),
                Value::Char(found) => i128::from(u32::from(found)),
                _ => unreachable!("an integer, a truth or a character"),
            }).collect();
            numbers.sort_unstable();
            for (number, room) in numbers.into_iter().zip(bytes.chunks_exact_mut(size)) {
                let value = match kind {
                    Kind::Int(int) => Value::Int(int, number),
                    Kind::Bool => Value::Bool(number != 0),
                    _ => Value::Char(char::from_u32(number as u32).expect("a character read from the store")),
                };
                kind.write(&value, room);
            }
            true
        }) == Some(true)
    }

    /// Adds a copy of each item of `given` after the last, of a list.
    fn extend(&self, given: &Items) {
        // Taken out first: what is given may be a part of this list.
        if let Some((kind, added)) = given.bytes(|kind, added| (kind, added.to_vec())) {
            if let Kept::Bytes(of, bytes) = &mut *self.kept.borrow_mut() {
                if *of == kind {
                    bytes.extend_from_slice(&added);
                    return;
                }
            }
        }
        for at in 0..given.len() {
            let item = given.get(at).expect("an item of the store");
            self.push(fresh(&item));
        }
    }

    /// The items from `from` to `to`, where they are: the cells of those items, or a part of
    /// a store of bytes.
    fn part(self: &Rc<Items>, from: usize, to: usize) -> Rc<Items> {
        match &*self.kept.borrow() {
            Kept::Cells(cells) => Items::of(cells[from..to].to_vec()),
            Kept::Bytes(..) => Rc::new(Items { kept: RefCell::new(Kept::Part(self.clone(), from, to)) }),
            Kept::Part(store, start, _) => store.part(start + from, start + to),
        }
    }

    /// A store of its own with the same items, of a store of bytes; `None` for cells.
    fn copy(&self) -> Option<Rc<Items>> {
        self.bytes(|kind, bytes| Items::of_bytes(kind, bytes.to_vec()))
    }

    /// The bytes of a store of `byte` kept as bytes; `None` for any other.
    fn byte_values(&self) -> Option<Vec<u8>> {
        self.bytes(|kind, bytes| (kind == Kind::Int(IntTy::Byte)).then(|| bytes.to_vec())).flatten()
    }

    /// Writes `given` over the first items of a store of `byte`, as many as the two have.
    fn put_bytes(&self, given: &[u8]) {
        let written = self.bytes_mut(|kind, bytes| {
            let fits = kind == Kind::Int(IntTy::Byte);
            if fits {
                let count = given.len().min(bytes.len());
                bytes[..count].copy_from_slice(&given[..count]);
            }
            fits
        });
        if written != Some(true) {
            for (slot, byte) in self.cells().iter().zip(given) {
                *slot.borrow_mut() = Value::Int(IntTy::Byte, i128::from(*byte));
            }
        }
    }

    /// Adds `given` after the last item of a list of `byte`.
    fn add_bytes(&self, given: &[u8]) {
        if let Kept::Bytes(Kind::Int(IntTy::Byte), bytes) = &mut *self.kept.borrow_mut() {
            bytes.extend_from_slice(given);
            return;
        }
        self.cells_mut().extend(given.iter().map(|byte| byte_cell(*byte)));
    }
}

/// A part of a `$"..."` whose values are computed and not yet written.
#[derive(Clone, Debug)]
pub enum FmtPiece {
    Text(Rc<str>),
    Value(Value, Option<Spec>, Span),
    /// A `$"..."` inside the line, written there or kept in a variable.
    Line(Rc<Vec<FmtPiece>>, Option<Spec>),
}

#[derive(Clone, Debug)]
pub enum Value {
    Int(IntTy, i128),
    /// A `float` is kept as the `double` that holds it exactly, and every operation on it
    /// is done in `f32`.
    Float(FloatTy, f64),
    Bool(bool),
    Char(char),
    Str(Rc<String>),
    Fmt(Rc<String>),
    /// A `$"..."` kept in a variable: its values, looked at where it was kept, and the text
    /// between them; written each time the variable is used (choice 2343).
    FmtKept(Rc<Vec<FmtPiece>>),
    Void,
    Null,
    /// The struct's name and its fields in declaration order.
    Struct(Rc<str>, Rc<Fields>),
    /// The enum's name (`Result` for the built-in one), the variant's position and what it
    /// carries.
    Enum(Rc<str>, usize, Rc<Vec<Cell>>),
    /// `List<T>`: every item in a cell of its own, so that an item can be lent.
    List(Rc<Items>),
    /// `HashMap<K, V>`: under each key, the key as it was given and the cell of the value.
    /// A hash table; the design promises no order (see `Table`).
    Map(Rc<RefCell<Entries>>),
    /// `T[N]`: every item in a cell of its own. A value: a copy gets cells of its own.
    Array(Rc<Items>),
    /// `read T[]` / `ref T[]`: the cells of the items it looks at.
    Slice(Rc<Items>),
    /// `text.asBytes()` and the slices of it: bytes `start..end` of the text, read where they
    /// are. A byte is made into a value when it is read, so looking at a text's bytes costs
    /// nothing however long the text is; a cell for each byte made `asBytes` as slow as the
    /// text is long, and a search that took the bytes at each step as slow as its square.
    Bytes(Rc<String>, usize, usize),
    /// The address of a named function: its name.
    Func(Rc<str>),
    /// `HashSet<T>`: the items, each under itself as the key.
    Set(Rc<RefCell<Table<Value>>>),
    /// What `format` writes into.
    Formatter(Rc<RefCell<String>>),
    /// `T*`
    Ptr(Cell),
    /// `shared T`: one owner of the value. `Rc` counts the owners; a borrow of what it points
    /// to holds the cell inside, not the `Held`, so it does not count as an owner.
    Shared(Rc<Held>),
    /// `weak T`: looks at a `shared` value without owning it.
    Weak(std::rc::Weak<Held>),
    /// `read T` / `ref T`
    Borrow(Cell),
    /// What goes over a text: `text.chars()`, `text.split(',')`. A copy goes on with the
    /// same place in the text, but the checker lets it be used from one name only.
    Iter(Rc<RefCell<Cursor>>),
    /// `StreamReader`. A moved reader is shared with its old place, as every value is here.
    Reader(Rc<RefCell<Reader>>),
    /// `StreamWriter`. A moved writer is taken out of its old place, so that it ends where
    /// compiled code ends it, and writes its buffer there.
    Writer(Rc<RefCell<Writer>>),
    /// `reader.lines()`.
    Lines(Rc<RefCell<Lines>>),
    /// `CancellationSource`
    Source(Rc<RefCell<Cancel>>),
    /// `CancellationToken`; `CancellationToken.None` looks at no source.
    Token(Option<Rc<RefCell<Cancel>>>),
    /// `Task<R>`: a task started with `Task.run`, by the call of an async function, or by
    /// `Task.delay`.
    Task(Rc<RefCell<Task>>),
    /// `TaskGroup`: the tasks given to it that have not been let go of yet.
    Group(Rc<RefCell<Group>>),
    /// An end of a channel: a `Channel<T>`, which receives, or a `Sender<T>`. A copy is the
    /// same end; `.clone()` makes another.
    Chan(Rc<ChanEnd>),
    /// `TcpListener`, which does not block. Closed when the last place that holds it lets it
    /// go: a moved value leaves its place empty, so that is where compiled code closes it.
    Listener(Rc<std::net::TcpListener>),
    /// `UnixListener`, the same at a path, whose file is taken away when it is let go.
    UnixListener(Rc<crate::net::UnixListening>),
    /// `TcpStream`, which does not block, and `UnixStream`, held the same way: their calls are
    /// those of any connection.
    Socket(Rc<std::net::TcpStream>),
    /// `CString`: the bytes of a text and a zero byte after them, where C can read them.
    CStr(Rc<std::ffi::CString>),
    /// `raw T`: an address, and the block of `Memory.allocate` it was made from (see `raw`).
    /// `null` is `Value::Null` until it meets an address.
    Raw(RawPtr),
}

/// What a `CancellationSource` and its tokens look at: whether it is cancelled, and the
/// `Task.delay` timers that end early when it is.
#[derive(Debug, Default)]
pub struct Cancel {
    cancelled: bool,
    /// The keys of the timers, in `State::timers`, of the delays given a token of it.
    delays: Vec<(u64, u64)>,
    /// The fibers that wait for the network or for a thread, given a token of it.
    waits: Vec<usize>,
    /// The key of its own timer in `State::timers`, from `CancellationSource.after(ms)` or
    /// `source.cancelAfter(ms)`: a new time takes the place of the one before.
    clock: Option<(u64, u64)>,
    /// The sources linked to it (`CancellationSource.linked`, 1775), cancelled with it; those
    /// that are gone are let go of now and then.
    linked: Vec<std::rc::Weak<RefCell<Cancel>>>,
}

/// A `TaskGroup` (1716 to 1719): its tasks, of which those that have ended are let go of the next
/// time the group is looked at, and the limit `whenRoom` waits for.
#[derive(Debug)]
pub struct Group {
    tasks: Vec<Rc<RefCell<Task>>>,
    limit: Option<usize>,
}

/// A channel: the items sent and not received yet, in the order they were sent, and how many
/// ends of each kind are alive. The fibers that wait on it are in `State::chan_waits`. What is
/// left in it ends with the last end.
#[derive(Debug)]
pub struct Chan {
    items: RefCell<VecDeque<Value>>,
    room: usize,
    senders: std::cell::Cell<usize>,
    receivers: std::cell::Cell<usize>,
}

impl ChanWait {
    /// Whether the fiber can go on: for a `select`, an arm can, or every channel of it has
    /// ended.
    fn ready(&self) -> bool {
        match self.select.is_empty() {
            true => self.chan.ready(self.sends),
            false => self.select.iter().any(|(chan, sends)| chan.can(*sends)) || self.select.iter().all(|(chan, sends)| chan.ended(*sends)),
        }
    }
}

impl Chan {
    /// Whether an arm of a `select` can go on: an item to receive, or room for one with an
    /// end that receives.
    fn can(&self, sends: bool) -> bool {
        match sends {
            true => self.receivers.get() > 0 && self.items.borrow().len() < self.room,
            false => !self.items.borrow().is_empty(),
        }
    }

    /// Whether an arm of a `select` is never chosen again: no end receives what it would
    /// send, or nothing is left and no end sends.
    fn ended(&self, sends: bool) -> bool {
        match sends {
            true => self.receivers.get() == 0,
            false => self.senders.get() == 0 && self.items.borrow().is_empty(),
        }
    }

    /// Whether a fiber that waits to send (`sends`) or to receive can go on: there is room, or
    /// an item, or no end of the other kind is left.
    fn ready(&self, sends: bool) -> bool {
        match sends {
            true => self.receivers.get() == 0 || self.items.borrow().len() < self.room,
            false => self.senders.get() == 0 || !self.items.borrow().is_empty(),
        }
    }
}

/// One end of a channel, counted while it lives: a `Sender<T>` when `sends`, a `Channel<T>`
/// otherwise.
#[derive(Debug)]
pub struct ChanEnd {
    chan: Rc<Chan>,
    sends: bool,
}

impl ChanEnd {
    fn new(chan: &Rc<Chan>, sends: bool) -> Rc<ChanEnd> {
        let count = if sends { &chan.senders } else { &chan.receivers };
        count.set(count.get() + 1);
        Rc::new(ChanEnd { chan: chan.clone(), sends })
    }
}

impl Drop for ChanEnd {
    fn drop(&mut self) {
        let count = if self.sends { &self.chan.senders } else { &self.chan.receivers };
        count.set(count.get() - 1);
    }
}

/// What is left in a channel is let go with `let_go`, however deep it is.
impl Drop for Chan {
    fn drop(&mut self) {
        for item in self.items.get_mut().drain(..) {
            let_go(item);
        }
    }
}

/// An arm of a `select` as it starts: the channel, whether it sends, the item computed then.
type SelectArmAt = (Rc<Chan>, bool, Option<Value>);

/// A fiber that waits on a channel, to send (`sends`) or to receive; or, in a `select`, on
/// each of `select` (and then `chan` is the first of them).
struct ChanWait {
    fiber: usize,
    chan: Rc<Chan>,
    sends: bool,
    select: Vec<(Rc<Chan>, bool)>,
    /// Given a token, so it can say it was cancelled: a task let go by an exit with an error
    /// ends it (choice 1692).
    told: bool,
}

/// What a fiber waits for outside the run: a socket to be ready to read (or, `true`, to
/// write), or a piece of work on a thread of its own to end.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Outside {
    Socket(crate::sys::RawFd, bool),
    Work(u64),
}

/// What the clock of a run ends when its time comes.
enum Timer {
    /// `Task.delay(ms)`, and with a token, `Task.delay(ms, read token)`: the task then gives
    /// `Ok()`, and the source no longer has to end it.
    Delay { task: std::rc::Weak<RefCell<Task>>, token: Option<std::rc::Weak<RefCell<Cancel>>> },
    /// `CancellationSource.after(ms)`: the source is cancelled, if it is still there.
    Cancel(std::rc::Weak<RefCell<Cancel>>),
}

/// The `Cancelled { }` that a cancelled wait gives.
fn cancelled() -> Value {
    Value::Struct("std.Cancelled".into(), Fields::plain(Vec::new()))
}

/// A task. Every task that runs code is a fiber: a thread of its own, of which one runs at a
/// time (see `Sched`).
#[derive(Debug)]
pub struct Task {
    state: TaskState,
    /// Where it was started, for the message of a panic inside it.
    started: Span,
    /// The fibers that wait for it to end.
    waiters: Vec<usize>,
    /// The fiber of an async task: an exit with an error that lets the task go ends the waits
    /// in it that can say so (1691). A task of `Task.run` is not let go, as a thread is not.
    fiber: Option<usize>,
    /// Under a `TaskGroup`: given to one as it starts, or started by a task that is, or given to
    /// one later (choice 2632). A panic in it ends it alone (see `isolates_now`).
    bounded: bool,
}

#[derive(Debug)]
enum TaskState {
    /// Started with `Task.run` and not waited for yet: such a task runs when it is waited for,
    /// so the order of a program without async functions is the order of its waits. The
    /// function and what it is given.
    Lazy(Rc<str>, Vec<Value>),
    /// Running on its fiber, or waiting there; or a `Task.delay` whose time has not come.
    Running,
    /// Ended, with what its function returned, until the one that waits takes it.
    Done(Option<Value>),
    /// Ended by a panic under a group, which was told: whoever waits for it panics in turn.
    Panicked,
}

/// What a fiber takes to the thread it runs on: the values of one program are only ever used
/// by the fiber that has the turn.
struct Baton<T>(T);

// SAFETY: a fiber touches the values of the program (`Rc`, `RefCell`) only while it has the
// turn, and the turn changes hands under the mutex of `Sched`, which orders every use before
// the hand-over before every use after it. The fiber is given what it reaches through the baton.
unsafe impl<T> Send for Baton<T> {}

/// Who has the turn among the fibers of one run. Fiber 0 is the thread that runs `main` or
/// the tests; every task that runs code gets a fiber of its own when it starts. A fiber gives
/// the turn away only where it waits, so a run goes the same way every time.
struct Sched {
    state: Mutex<State>,
}

struct State {
    /// A task under a `TaskGroup` panicked (choice 2634): the run ends with 1.
    panicked: bool,
    running: usize,
    next_fiber: usize,
    /// The fibers whose wait is over, in the order they get the turn.
    ready: VecDeque<usize>,
    /// The `Task.delay` tasks and the `CancellationSource.after` sources, by when they end on
    /// the clock of the run, then in the order they were made; each with the moment of the real
    /// clock before which it does not end. The clock of the run gives the order, so that it is
    /// the same on every run; the real clock holds a timer back until its time has really gone
    /// by since it was made, also after the run computed for longer than the clock moved.
    timers: BTreeMap<(u64, u64), (Instant, Timer)>,
    made: u64,
    /// The clock of the run, in milliseconds. It moves only when every fiber waits and a
    /// timer is next, so which timer ends first never depends on the speed of the machine;
    /// the run still sleeps until the time comes.
    now: u64,
    clock: Instant,
    /// The fibers that have a thread and have not ended.
    fibers: BTreeSet<usize>,
    /// What each fiber waits on for its turn, fiber 0 included: only the one that gets the
    /// turn is woken.
    wakers: HashMap<usize, std::sync::Arc<Condvar>>,
    /// What the thread-locals of the program hold, from the fiber that gives the turn away to
    /// the one that takes it.
    thread: Option<Thread>,
    /// A fiber stopped the run (a panic, `exit`): fiber 0 gets the turn, and this.
    stop: Option<Stop>,
    /// The interpreter itself failed on a fiber: fiber 0 goes on failing with it.
    crashed: Option<Box<dyn std::any::Any + Send>>,
    /// Fiber 0 is ending the other fibers after a stop: one that gets the turn unwinds.
    ending: bool,
    /// The fibers that wait for a socket or for work on a thread, by fiber.
    outside: BTreeMap<usize, Outside>,
    /// The fibers whose wait outside a cancel ended.
    cut: BTreeSet<usize>,
    /// What the threads of work tell the scheduler through, made when the first is started.
    wake: Option<crate::net::Wake>,
    works: u64,
    /// The tasks of `Task.run` started in this run, which run when they are waited for, or
    /// when a fiber is about to wait outside the run.
    lazy: Vec<std::rc::Weak<RefCell<Task>>>,
    /// The fibers that wait in `lock ... when` for their condition, in the order they began.
    lock_waits: Vec<LockWait>,
    /// The fibers that wait on a channel, in the order they began.
    chan_waits: Vec<ChanWait>,
    /// The fibers that wait on an atomic value (`wait(old)`), with the address of its cell, in
    /// the order they began: only a `notifyOne` or a `notifyAll` of the value wakes them, as in
    /// compiled code, where a change without one wakes nobody (2384).
    atomic_waits: Vec<(usize, usize)>,
    /// What chooses among the arms of a `select` that are ready together: the same numbers on
    /// every run, so a run goes the same way every time (1988).
    select_seed: u64,
    /// The fibers that wait in `group.whenRoom(read token)` or `group.whenAll(read token)`:
    /// a cancel, or the task being let go, makes them look again.
    group_waits: BTreeSet<usize>,
    /// The fibers of the async tasks an exit with an error let go (1691): every wait in them
    /// that can say so ends with `Cancelled`, now and from then on.
    cut_fibers: BTreeSet<usize>,
    /// The tasks each fiber waits for (`await`, `Task.whenAny`, `Task.whenAll`), so that a
    /// task let go lets them go too.
    awaiting: HashMap<usize, Vec<std::rc::Weak<RefCell<Task>>>>,
}

/// A fiber that waits in `lock ... when`: a `lock` block that ends on one of its values wakes
/// it to look again, and so does an owner of them that lets go, when it is left the only one.
struct LockWait {
    fiber: usize,
    /// The cells of what the values hold, by address.
    keys: Vec<usize>,
    /// The `shared` values, each with how many of its counted owners are not owners of the
    /// program: this one, and the copy the `lock` took of a value that lies in a place. Empty
    /// when one of the values is a static, which every task reaches.
    held: Vec<(Rc<Held>, usize)>,
    /// Given a token (2386): an exit with an error that lets this task go ends the wait.
    told: bool,
    /// Given a token that can be cancelled: the wait ends then, so it is never alone.
    cancellable: bool,
}

impl LockWait {
    /// Whether the fiber that waits is the only owner of every value, with nothing that looks
    /// at one of them (`weak`, beside the look the leak report keeps): no other task could
    /// change what it waits for.
    fn alone(&self) -> bool {
        !self.cancellable && !self.held.is_empty() && self.held.iter().all(|(held, extra)| Rc::strong_count(held) == extra + 1 && Rc::weak_count(held) == 1)
    }
}

// SAFETY: as for `Baton`: what `State` holds of the program is touched only by the fiber that
// has the turn, and only under the mutex.
unsafe impl Send for State {}

impl Sched {
    fn new() -> Sched {
        let state = State {
            panicked: false,
            running: 0,
            next_fiber: 1,
            ready: VecDeque::new(),
            timers: BTreeMap::new(),
            made: 0,
            now: 0,
            clock: Instant::now(),
            fibers: BTreeSet::new(),
            wakers: HashMap::from([(0, std::sync::Arc::new(Condvar::new()))]),
            thread: None,
            stop: None,
            crashed: None,
            ending: false,
            outside: BTreeMap::new(),
            cut: BTreeSet::new(),
            wake: None,
            works: 0,
            lazy: Vec::new(),
            lock_waits: Vec::new(),
            chan_waits: Vec::new(),
            atomic_waits: Vec::new(),
            select_seed: 0x9E37_79B9_7F4A_7C15,
            group_waits: BTreeSet::new(),
            cut_fibers: BTreeSet::new(),
            awaiting: HashMap::new(),
        };
        Sched { state: Mutex::new(state) }
    }

    /// Gives the turn to fiber `next` and wakes it.
    fn give(state: &mut State, next: usize) {
        state.running = next;
        if let Some(waker) = state.wakers.get(&next) {
            waker.notify_one();
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn wait_turn<'g>(&self, mut state: MutexGuard<'g, State>, me: usize) -> MutexGuard<'g, State> {
        let waker = state.wakers[&me].clone();
        while state.running != me {
            state = waker.wait(state).unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        state
    }

    /// Fiber `me`, which has said where it waits, gives the turn to `next` and waits to get it
    /// back.
    fn hand(&self, mut state: MutexGuard<'_, State>, me: usize, next: usize) -> Res<()> {
        state.thread = Some(Thread::take());
        Self::give(&mut state, next);
        let mut state = self.wait_turn(state, me);
        Self::resume(&mut state, me)
    }

    /// What fiber `me` does when the turn comes back to it.
    fn resume(state: &mut State, me: usize) -> Res<()> {
        if let Some(thread) = state.thread.take() {
            thread.put();
        }
        if me == 0 {
            if let Some(crash) = state.crashed.take() {
                std::panic::resume_unwind(crash);
            }
            if let Some(stop) = state.stop.take() {
                return Err(Unwind::Stop(Box::new(stop)));
            }
        } else if state.ending {
            ending();
            return Err(Unwind::Abandon);
        }
        Ok(())
    }

    /// Fiber `me` waits for something to end: the turn goes to the fiber that is ready first.
    fn block(&self, me: usize, at: Span) -> Res<()> {
        let mut state = self.lock();
        let next = Self::next(&mut state, at);
        self.hand(state, me, next)
    }

    /// When a timer ends on the real clock: at its time on the clock of the run, but not before
    /// `earliest`, its time counted from when it was made.
    fn due(state: &State, at: u64, earliest: Instant) -> Instant {
        (state.clock + Duration::from_millis(at)).max(earliest)
    }

    /// The fiber that gets the turn: the first that is ready. When none is, the time of the
    /// first timer comes. When there is no timer either, nothing could end a wait, and the
    /// run stops with a panic.
    fn next(state: &mut State, at: Span) -> usize {
        // A fiber of `lock ... when` that is left the only owner of what it waits for looks
        // again, and stops the run when the condition still fails.
        if state.lock_waits.iter().any(LockWait::alone) {
            let (alone, waiting): (Vec<LockWait>, Vec<LockWait>) = std::mem::take(&mut state.lock_waits).into_iter().partition(LockWait::alone);
            state.lock_waits = waiting;
            state.ready.extend(alone.iter().map(|wait| wait.fiber));
        }
        // A fiber that waits on a channel goes on once the channel lets it: what the fiber
        // that had the turn did there is seen here, when the turn changes hands.
        if state.chan_waits.iter().any(ChanWait::ready) {
            let (woken, waiting): (Vec<ChanWait>, Vec<ChanWait>) = std::mem::take(&mut state.chan_waits).into_iter().partition(ChanWait::ready);
            state.chan_waits = waiting;
            state.ready.extend(woken.iter().map(|wait| wait.fiber));
        }
        loop {
            if let Some(fiber) = state.ready.pop_front() {
                return fiber;
            }
            // Sockets and threads are waited for until the first timer is due.
            if !state.outside.is_empty() {
                let limit = state.timers.iter().next().map(|(key, (earliest, _))| Self::due(state, key.0, *earliest).saturating_duration_since(Instant::now()));
                if limit != Some(Duration::ZERO) {
                    Self::wait_outside(state, limit);
                    continue;
                }
            }
            let Some((&key, _)) = state.timers.iter().next() else {
                state.stop = Some(Stop::Diag(Diag::panic(at, "every task waits, and nothing is left that could end a wait")));
                return 0;
            };
            let (earliest, timer) = state.timers.remove(&key).expect("just seen");
            // A source that is gone cancels nothing, and is not waited for.
            if let Timer::Cancel(source) = &timer {
                if source.strong_count() == 0 {
                    continue;
                }
            }
            let due = Self::due(state, key.0, earliest);
            let now = Instant::now();
            if due > now {
                std::thread::sleep(due - now);
            }
            state.now = key.0;
            match timer {
                Timer::Delay { task, token } => {
                    let value = match &token {
                        Some(source) => {
                            if let Some(source) = source.upgrade() {
                                source.borrow_mut().delays.retain(|other| *other != key);
                            }
                            ok(Value::Void)
                        }
                        None => Value::Void,
                    };
                    if let Some(task) = task.upgrade() {
                        Self::end_timer(state, &task, value);
                    }
                }
                Timer::Cancel(source) => {
                    if let Some(source) = source.upgrade() {
                        source.borrow_mut().clock = None;
                        Self::cancel(state, &source);
                    }
                }
            }
        }
    }

    /// Waits for the sockets and the threads that fibers wait for, at most `limit`. Those
    /// that are ready are made ready, in the order of their fibers; the clock of the run goes
    /// on to the time that has gone by, since a wait outside is not the clock's to choose.
    fn wait_outside(state: &mut State, limit: Option<Duration>) {
        let mut sockets = Vec::new();
        let mut owners = Vec::new();
        for (&fiber, what) in &state.outside {
            if let Outside::Socket(fd, write) = *what {
                sockets.push((fd, write));
                owners.push(fiber);
            }
        }
        let hear = state.wake.as_ref().map(|wake| crate::net::fd_of(&wake.hear));
        if let Some(fd) = hear {
            sockets.push((fd, false));
        }
        let ready = crate::net::wait(&sockets, limit);
        let mut woken = false;
        for (fiber, ready) in owners.iter().zip(&ready) {
            if *ready {
                state.outside.remove(fiber);
                state.ready.push_back(*fiber);
                woken = true;
            }
        }
        if hear.is_some() && ready[sockets.len() - 1] {
            let ended = state.wake.as_ref().expect("heard").ended();
            for id in ended {
                let fiber = state.outside.iter().find(|(_, what)| **what == Outside::Work(id)).map(|(fiber, _)| *fiber);
                // Work whose fiber a cancel woke has no one waiting for it.
                if let Some(fiber) = fiber {
                    state.outside.remove(&fiber);
                    state.ready.push_back(fiber);
                    woken = true;
                }
            }
        }
        if woken {
            state.now = state.now.max(state.clock.elapsed().as_millis() as u64);
        }
    }

    /// A task that runs no code ends with `value`: those that wait for it are ready.
    fn end_timer(state: &mut State, task: &Rc<RefCell<Task>>, value: Value) {
        let mut task = task.borrow_mut();
        task.state = TaskState::Done(Some(value));
        let waiters = std::mem::take(&mut task.waiters);
        state.ready.extend(waiters);
    }

    /// `source.cancel()`: the delays given a token of it end now, with `Error(Cancelled { })`,
    /// in the order they were started. Cancelling again does nothing.
    fn cancel(state: &mut State, source: &Rc<RefCell<Cancel>>) {
        let (keys, waits) = {
            let mut source = source.borrow_mut();
            if source.cancelled {
                return;
            }
            source.cancelled = true;
            (std::mem::take(&mut source.delays), std::mem::take(&mut source.waits))
        };
        // The sources linked to it go first, as compiled code ends them: before its own waits.
        let linked = std::mem::take(&mut source.borrow_mut().linked);
        for child in linked.iter().filter_map(std::rc::Weak::upgrade) {
            Sched::cancel(state, &child);
        }
        // A wait for a socket or a thread ends at once; what the thread does goes on, and
        // what it gives is not lost where it can be kept (the input).
        for fiber in waits {
            if state.outside.remove(&fiber).is_some() {
                state.cut.insert(fiber);
                state.ready.push_back(fiber);
            } else if let Some(at) = state.chan_waits.iter().position(|wait| wait.fiber == fiber) {
                state.chan_waits.remove(at);
                state.cut.insert(fiber);
                state.ready.push_back(fiber);
            } else if let Some(at) = state.lock_waits.iter().position(|wait| wait.fiber == fiber) {
                // `lock (read token) ... when`: it looks at its condition again, then gives up.
                state.lock_waits.remove(at);
                state.ready.push_back(fiber);
            } else if state.group_waits.remove(&fiber) {
                state.ready.push_back(fiber);
            }
        }
        for key in keys {
            if let Some((_, Timer::Delay { task, .. })) = state.timers.remove(&key) {
                if let Some(task) = task.upgrade() {
                    Self::end_timer(state, &task, failed(cancelled()));
                }
            }
        }
    }

    /// An exit with an error lets `task` go (1691, 1692): a delay given a token ends with
    /// `Error(Cancelled { })`; an async task is marked, the wait it is in ends if it can say so
    /// (a socket, work on a thread, a channel given a token), and the tasks it waits for are let
    /// go in turn. A delay without a token, and a task of `Task.run`, run on (1693).
    fn cut(state: &mut State, task: &Rc<RefCell<Task>>) {
        if matches!(task.borrow().state, TaskState::Running) {
            let delay = state
                .timers
                .iter()
                .find(|(_, (_, timer))| matches!(timer, Timer::Delay { task: of, token: Some(_) } if std::ptr::eq(of.as_ptr(), Rc::as_ptr(task))))
                .map(|(key, _)| *key);
            if let Some(key) = delay {
                if let Some((_, Timer::Delay { token: Some(source), .. })) = state.timers.remove(&key) {
                    if let Some(source) = source.upgrade() {
                        source.borrow_mut().delays.retain(|other| *other != key);
                    }
                }
                Self::end_timer(state, task, failed(cancelled()));
                return;
            }
        }
        let Some(fiber) = task.borrow().fiber else { return };
        if matches!(task.borrow().state, TaskState::Done(_)) || !state.cut_fibers.insert(fiber) {
            return;
        }
        if state.outside.remove(&fiber).is_some() {
            state.cut.insert(fiber);
            state.ready.push_back(fiber);
        } else if let Some(at) = state.chan_waits.iter().position(|wait| wait.fiber == fiber && wait.told) {
            state.chan_waits.remove(at);
            state.cut.insert(fiber);
            state.ready.push_back(fiber);
        } else if let Some(at) = state.lock_waits.iter().position(|wait| wait.fiber == fiber && wait.told) {
            state.lock_waits.remove(at);
            state.ready.push_back(fiber);
        } else if state.group_waits.remove(&fiber) {
            state.ready.push_back(fiber);
        }
        let awaited = state.awaiting.get(&fiber).cloned().unwrap_or_default();
        for other in awaited.iter().filter_map(std::rc::Weak::upgrade) {
            Self::cut(state, &other);
        }
    }

    /// Fiber `me` has ended by a panic under a group, which was told: whoever waits for its
    /// task panics in turn, a group lets it go, and the run goes on and ends with 1 (2634).
    fn finish_panicked(&self, me: usize, task: Option<Rc<RefCell<Task>>>, at: Span) {
        let mut state = self.lock();
        state.fibers.remove(&me);
        state.wakers.remove(&me);
        state.panicked = true;
        if let Some(task) = &task {
            let mut task = task.borrow_mut();
            task.state = TaskState::Panicked;
            let waiters = std::mem::take(&mut task.waiters);
            state.ready.extend(waiters);
        }
        let next = Self::next(&mut state, at);
        drop(task);
        state.thread = Some(Thread::take());
        Self::give(&mut state, next);
    }

    /// Fiber `me` has ended with `result`: its task gets what it returned, and the turn goes
    /// on. A stop goes to fiber 0.
    fn finish(&self, me: usize, task: Option<Rc<RefCell<Task>>>, result: Result<Value, Unwind>, at: Span) {
        let mut state = self.lock();
        state.fibers.remove(&me);
        state.wakers.remove(&me);
        let next = match result {
            Ok(value) => {
                if let Some(task) = &task {
                    let mut task = task.borrow_mut();
                    task.state = TaskState::Done(Some(value));
                    let waiters = std::mem::take(&mut task.waiters);
                    state.ready.extend(waiters);
                }
                Self::next(&mut state, at)
            }
            Err(Unwind::Abandon) => 0,
            Err(Unwind::Stop(stop)) => {
                state.stop = Some(*stop);
                0
            }
            Err(_) => unreachable!("`return` ends at its call, `break` and `continue` at their loop"),
        };
        // Let go before the turn goes on, on every way out (see where fibers are started).
        drop(task);
        state.thread = Some(Thread::take());
        Self::give(&mut state, next);
    }
}

/// What every fiber of one run reaches: the output, the world around the program, what a
/// test wrote to the standard error, and the scheduler. Only the fiber that has the turn
/// touches them.
struct Shared<'e> {
    out: RefCell<&'e mut dyn Write>,
    world: RefCell<World<'e>>,
    input: RefCell<crate::input::Input>,
    test_err: RefCell<String>,
    sched: Sched,
    /// The functions of C the program calls (see `ffi`).
    ffi: crate::ffi::Library,
    /// The programs `System.start` started and that have not been waited for, by number.
    children: RefCell<HashMap<i64, Kid>>,
    /// The files of the program, for a panic that must be shown where it happens: in a
    /// function C called (see `Interp::die`).
    sources: &'e crate::source::Sources,
    /// The values of SG an `export` function gave C to keep (`T*`), by the address C holds.
    handles: RefCell<HashMap<usize, Handle>>,
}

/// A value of SG that C holds: an `export` function gave it as a `T*`, and C gives it back,
/// or lends it, by its address.
struct Handle {
    value: Cell,
    ty: Ty,
    /// Lent to the calls in progress: how many `read` borrows, or -1 for a `ref` one; and the
    /// function that took the first.
    lent: i32,
    lent_to: String,
}

/// A program `System.start` started. What it writes to an output it shares with the run is read
/// by a thread of its own and written out to the run's when it is waited for, since the run's
/// output need not be the stream of the process (`copies`, with whether it is the standard error).
struct Kid {
    child: Child,
    copies: Vec<(std::thread::JoinHandle<Vec<u8>>, bool)>,
}

/// A program the run started: through std's `Command`, or at a pseudo console of Windows, which
/// `Command` cannot give it (2043).
enum Child {
    Plain(std::process::Child),
    #[cfg(windows)]
    Console(crate::sys::ConsoleChild),
}

impl Child {
    fn wait(&mut self) -> std::io::Result<std::process::ExitStatus> {
        match self {
            Child::Plain(child) => child.wait(),
            #[cfg(windows)]
            Child::Console(child) => child.wait(),
        }
    }

    fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        match self {
            Child::Plain(child) => child.try_wait(),
            #[cfg(windows)]
            Child::Console(child) => child.try_wait(),
        }
    }
}

/// The numbers of `ways` that `System.start` and `System.run` are given.
fn ways_of(value: &Value) -> Vec<i128> {
    cells_of(value)
        .cells().iter()
        .map(|cell| match &*cell.borrow() {
            Value::Int(_, number) => *number,
            _ => unreachable!("the checker makes it a number"),
        })
        .collect()
}

/// The texts of a `read List<string>`.
fn texts_of(value: &Value) -> Vec<String> {
    match value {
        Value::List(items) => items
            .cells()
            .iter()
            .map(|item| match &*item.borrow() {
                Value::Str(text) => text.to_string(),
                _ => unreachable!("the checker makes it a list of texts"),
            })
            .collect(),
        _ => unreachable!("the checker makes it a list"),
    }
}

/// An end of a pipe that `System.pipeEnds` made and still owns, as a file of its own the program
/// started is given; the end itself stays open until `System.closeEnd`.
fn end_copy(end: i128) -> std::io::Result<std::fs::File> {
    // SAFETY: the end was made by `System.pipeEnds` and is closed only by `System.closeEnd`; the
    // file made of it here is not dropped, so it does not close it.
    let file = std::mem::ManuallyDrop::new(unsafe { crate::sys::file_of_fd(end as crate::sys::RawFd) });
    file.try_clone()
}

/// The three streams of a program about to start, where `ways` says (see
/// `SystemCall::Start`), and the ends of the pipes read here: its output and its standard error
/// when they are this run's (copied out) or kept by its `Process`. The files are opened here, so
/// one that cannot be is the error before the program starts.
struct Streams {
    input: std::process::Stdio,
    output: std::process::Stdio,
    error: std::process::Stdio,
    out_pipe: Option<std::io::PipeReader>,
    err_pipe: Option<std::io::PipeReader>,
}

impl Streams {
    /// `terminal`: the end of the pseudo terminal made for the program (2043), for the streams
    /// whose way is 7.
    fn of(ways: &[i128], paths: &[String], terminal: Option<&std::fs::File>) -> std::io::Result<Streams> {
        use std::process::Stdio;
        let os = crate::names::os_of;
        let at_terminal = |way: i128| -> std::io::Result<Option<Stdio>> {
            match (way, terminal) {
                (7, Some(end)) => Ok(Some(Stdio::from(end.try_clone()?))),
                _ => Ok(None),
            }
        };
        let input = match ways[0] {
            0 => Stdio::inherit(),
            1 => Stdio::null(),
            4 => Stdio::from(std::fs::File::open(os(&paths[0]))?),
            5 => Stdio::from(end_copy(ways[3])?),
            7 => at_terminal(7)?.unwrap_or_else(Stdio::null),
            _ => Stdio::piped(),
        };
        // Where an output goes: a pipe read here, nothing, a file, or the end of a pipe; with a
        // second handle of it when the standard error goes there too.
        let outlet = |way: i128, path: &str, end: i128, twice: bool| -> std::io::Result<(Stdio, Option<Stdio>, Option<std::io::PipeReader>)> {
            if let Some(first) = at_terminal(way)? {
                let second = match twice {
                    true => at_terminal(way)?,
                    false => None,
                };
                return Ok((first, second, None));
            }
            Ok(match way {
                2 => (Stdio::null(), twice.then(Stdio::null), None),
                3 | 4 => {
                    let file = std::fs::OpenOptions::new().write(true).create(true).truncate(way == 3).append(way == 4).open(os(path))?;
                    let second = twice.then(|| file.try_clone()).transpose()?.map(Stdio::from);
                    (Stdio::from(file), second, None)
                }
                5 => {
                    let file = end_copy(end)?;
                    let second = twice.then(|| file.try_clone()).transpose()?.map(Stdio::from);
                    (Stdio::from(file), second, None)
                }
                _ => {
                    let (reader, writer) = std::io::pipe()?;
                    let second = twice.then(|| writer.try_clone()).transpose()?.map(Stdio::from);
                    (Stdio::from(writer), second, Some(reader))
                }
            })
        };
        let joined = ways[2] == 6;
        let (output, second, out_pipe) = outlet(ways[1], &paths[1], ways[4], joined)?;
        let (error, err_pipe) = match second {
            Some(second) => (second, None),
            None => {
                let (error, _, pipe) = outlet(ways[2], &paths[2], -1, false)?;
                (error, pipe)
            }
        };
        Ok(Streams { input, output, error, out_pipe, err_pipe })
    }
}

/// What a thread keeps of the program running on it, taken to the thread a task runs on
/// and brought back.
struct Thread {
    streams: Option<[Cell; 3]>,
    ending: bool,
    live: Live,
}

impl Thread {
    fn take() -> Thread {
        Thread {
            streams: STREAMS.with(|streams| streams.borrow_mut().take()),
            ending: ENDING.with(|ending| ending.get()),
            live: LIVE.with(|live| std::mem::take(&mut *live.borrow_mut())),
        }
    }

    fn put(self) {
        STREAMS.with(|streams| *streams.borrow_mut() = self.streams);
        ENDING.with(|ending| ending.set(self.ending));
        LIVE.with(|live| *live.borrow_mut() = self.live);
    }
}

/// How many bytes a writer keeps before it writes them, in the interpreter and in compiled
/// code alike: a program that reads its own file back sees the same bytes in both.
const STREAM_BUFFER: usize = 65536;

/// The longest line, or text, the reader of a connection gives unless told otherwise.
const READER_LIMIT: usize = 65536;

/// The turn given away for a call of C (`Interp::c_leave`): the work the scheduler waits
/// for, and where its end is told.
struct Leave {
    id: u64,
    done: std::sync::Arc<crate::net::Done>,
}

/// `State::running` while no fiber has the turn and a thread looks for the next.
const NOBODY: usize = usize::MAX;

/// What `Memory.addressOf` gave an address for: the cell of the value, and its type.
type Given = (std::rc::Weak<RefCell<Value>>, Ty);

thread_local! {
    /// The interpreter that is in a call of C on this thread, for C to call an `export`
    /// function through (see `enter`); null when none is.
    static ENTERED: Flag<*mut std::ffi::c_void> = const { Flag::new(std::ptr::null_mut()) };
    /// The turn the call of C on this thread gave away, for a function C calls back to take
    /// it again (see `Interp::entered`).
    static LEFT: RefCell<Option<Leave>> = const { RefCell::new(None) };
    /// The addresses `Memory.addressOf` gave on this thread: the cell of the value, and its
    /// type, for `(ref T)data` to find it again and check it.
    static ADDRESSES: RefCell<HashMap<usize, Given>> = RefCell::new(HashMap::new());
    /// `Stdin`, `Stdout` and `Stderr` of the program running on this thread.
    static STREAMS: RefCell<Option<[Cell; 3]>> = const { RefCell::new(None) };
    /// The program is ending with a panic or `exit`: a writer that ends now does not write
    /// its buffer, as in compiled code, where nothing runs after them.
    static ENDING: Flag<bool> = const { Flag::new(false) };
    /// The task the fiber of this thread runs, where it was started and its function's name: a
    /// panic in one under a `TaskGroup` ends that task alone (choices 2619, 2621 to 2634).
    static FIBER_TASK: RefCell<Option<FiberTask>> = const { RefCell::new(None) };
    /// The `lock` blocks this fiber is in: a panic in one ends the run (choice 2622).
    static LOCKS: Flag<usize> = const { Flag::new(0) };
    /// A panic ends this fiber's task alone and unwinds it: what it holds is let go and disposed
    /// of, and the tasks it started are let go and waited for.
    static UNWINDING: Flag<bool> = const { Flag::new(false) };
    /// That panic, not told yet: it is told before anything else runs (`Interp::tell_untold`).
    static UNTOLD: RefCell<Option<Diag>> = const { RefCell::new(None) };
}

/// The task of a fiber, where it was started and its function's name (`FIBER_TASK`).
type FiberTask = (std::rc::Weak<RefCell<Task>>, Span, Rc<str>);

/// Whether a panic now ends this fiber's task alone: one under a group, outside a `lock` block,
/// and not while another panic unwinds it.
fn isolates_now() -> bool {
    crate::emit_c::PANIC_ISOLATES && !UNWINDING.with(Flag::get) && LOCKS.with(Flag::get) == 0 && bounded_now()
}

/// Whether the task of this fiber is under a group, so that the tasks it starts are too.
fn bounded_now() -> bool {
    FIBER_TASK.with(|task| task.borrow().as_ref().and_then(|(task, _, _)| task.upgrade()).is_some_and(|task| task.try_borrow().is_ok_and(|task| task.bounded)))
}

/// Whether this fiber unwinds a panic that ends its task alone, with no other stop of the run.
fn unwinding_alone() -> bool {
    UNWINDING.with(Flag::get) && !ENDING.with(Flag::get)
}

/// Where the system's last error of a fiber is kept (see `Interp::errno`): on Windows beside
/// `errno`, elsewhere `errno` itself.
const LAST_ERROR: usize = if cfg!(windows) { 1 } else { 0 };

/// What C calls for an `export` function of the program, through the stub the library of
/// wrappers has for it: on a thread in a call of C, the interpreter of that call runs the
/// function. C is not unwound through: a panic ends the process (see `Interp::die`).
///
/// # Safety
///
/// Called only by the stubs the library of wrappers was built with: `args` holds the address
/// of each argument, as the C type of the parameter, and `ret` has room for what it gives.
pub(crate) unsafe extern "C" fn enter(number: std::ffi::c_int, name: *const std::ffi::c_char, args: *mut *mut std::ffi::c_void, ret: *mut std::ffi::c_void) {
    let me = ENTERED.with(|entered| entered.get());
    if me.is_null() {
        // SAFETY: the stub gives its name as a text that ends in a zero byte.
        let name = unsafe { std::ffi::CStr::from_ptr(name) }.to_string_lossy();
        let _ = writeln!(std::io::stderr(), "error: C called `{name}` on a thread where the interpreter is in no call of C\n  = note: the interpreter runs a function C calls only during a call of C on the same thread; compiled code (`sg build`) takes it on any thread");
        std::process::exit(1);
    }
    // SAFETY: `ENTERED` holds the interpreter that is in a call of C on this thread, and it
    // touches nothing of itself until the call returns (see `Interp::call_c`).
    let interp = unsafe { &mut *me.cast::<Interp<'static, 'static>>() };
    interp.entered(number as usize, args, ret);
}

/// What C's library holds for its streams, given on: what a function of C wrote with `printf`
/// or `puts` goes out before what the program prints next.
fn c_stdio_flush() {
    extern "C" {
        fn fflush(stream: *mut std::ffi::c_void) -> std::ffi::c_int;
    }
    // SAFETY: `fflush(NULL)` gives on every stream of C that is open for output.
    unsafe {
        fflush(std::ptr::null_mut());
    }
}

/// Makes `Stdin`, `Stdout` and `Stderr` for a program that starts.
fn open_streams() {
    let writer = |sink| cell(Value::Writer(Rc::new(RefCell::new(Writer { sink, buffer: Vec::new(), failed: None, seekable: false, pipe: false, both: false }))));
    let stdin = cell(Value::Reader(Rc::new(RefCell::new(Reader { file: None, net: None, pipe: None, done: 0, seekable: false }))));
    STREAMS.with(|streams| *streams.borrow_mut() = Some([stdin, writer(Sink::Stdout), writer(Sink::Stderr)]));
    ENDING.with(|ending| ending.set(false));
    PENDING.with(|pending| pending.borrow_mut().clear());
}

/// What `Stdin`, `Stdout` or `Stderr` names: a `ref` to the stream.
fn stream_slot(name: &str) -> Option<Cell> {
    let at = ["Stdin", "Stdout", "Stderr"].iter().position(|known| *known == name)?;
    STREAMS.with(|streams| streams.borrow().as_ref().map(|streams| cell(Value::Borrow(streams[at].clone()))))
}

fn ending() {
    ENDING.with(|ending| ending.set(true));
}

/// The fields of a struct value, in declaration order. Those of an `IDisposable` type name it,
/// and are handed to `PENDING` when the last place that holds them lets them go: the
/// interpreter then runs `dispose` on them (see `Interp::disposals`), as compiled code does
/// where it drops the value.
#[derive(Debug)]
pub struct Fields {
    cells: Vec<Cell>,
    /// The `IDisposable` type the value is of, until it is disposed of.
    disposed_as: Option<Rc<str>>,
}

impl Fields {
    fn plain(cells: Vec<Cell>) -> Rc<Fields> {
        Rc::new(Fields { cells, disposed_as: None })
    }
}

impl std::ops::Deref for Fields {
    type Target = Vec<Cell>;
    fn deref(&self) -> &Vec<Cell> {
        &self.cells
    }
}

impl Drop for Fields {
    fn drop(&mut self) {
        // A panic and `exit` dispose of nothing, as in compiled code.
        if let Some(name) = self.disposed_as.take() {
            if !ENDING.try_with(Flag::get).unwrap_or(true) {
                let cells = std::mem::take(&mut self.cells);
                let _ = PENDING.try_with(|pending| pending.borrow_mut().push((name, cells)));
            }
        }
    }
}

thread_local! {
    /// The values of `IDisposable` types that their last owner let go, in the order it did,
    /// waiting for their `dispose`.
    static PENDING: RefCell<Vec<(Rc<str>, Vec<Cell>)>> = const { RefCell::new(Vec::new()) };
}

/// What a `shared` value points to.
#[derive(Debug)]
pub struct Held {
    value: Cell,
    /// `shared checked`: the borrows of the value in progress.
    lock: Option<RefCell<Lock>>,
    /// Its number in `LIVE`.
    id: usize,
}

impl Held {
    fn new(value: Value, checked: bool, made: Span) -> Rc<Held> {
        let id = LIVE.with(|live| {
            let mut live = live.borrow_mut();
            live.next += 1;
            live.next
        });
        let held = Rc::new(Held { value: cell(value), lock: checked.then(|| RefCell::new(Lock::default())), id });
        LIVE.with(|live| live.borrow_mut().held.insert(id, (Rc::downgrade(&held), made)));
        held
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // The program may be ending with this thread's storage already gone.
        let _ = LIVE.try_with(|live| live.borrow_mut().held.remove(&self.id));
    }
}

/// The `shared` values alive on this thread, by number, each with where it was made: what is
/// left when a program or a test ends holds itself up, and is reported.
#[derive(Default)]
struct Live {
    held: HashMap<usize, (std::rc::Weak<Held>, Span)>,
    next: usize,
}

thread_local! {
    static LIVE: RefCell<Live> = RefCell::new(Live::default());
}

/// The borrows of a `shared checked` value in progress: where each began.
#[derive(Debug, Default)]
struct Lock {
    reads: Vec<Span>,
    write: Option<Span>,
}

/// A borrow of a `shared checked` value in progress; it ends when this is dropped.
struct Guard {
    held: Rc<Held>,
    write: bool,
    /// Lent to read while the arguments of a method that changes it are computed.
    reserved: bool,
    span: Span,
    /// The type it holds, for the message of a conflict.
    what: String,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let Some(lock) = &self.held.lock else { return };
        let mut lock = lock.borrow_mut();
        if self.write {
            lock.write = None;
        } else if let Some(at) = lock.reads.iter().rposition(|span| *span == self.span) {
            lock.reads.remove(at);
        }
    }
}

/// The name of what a value is, for the leak report.
fn kind_name(value: &Value) -> String {
    match value {
        Value::Struct(name, _) | Value::Enum(name, ..) => short_name(name).to_string(),
        Value::Int(ty, _) => ty.name().to_string(),
        Value::Str(_) => "string".to_string(),
        Value::List(_) => "List".to_string(),
        Value::Map(_) => "HashMap".to_string(),
        Value::Set(_) => "HashSet".to_string(),
        _ => "value".to_string(),
    }
}

/// Whether a value owns, somewhere inside it, one of the `shared` values numbered in `ids`.
fn owns_any(value: &Value, ids: &[usize]) -> bool {
    match value {
        Value::Shared(held) => ids.contains(&held.id),
        Value::Struct(_, fields) => fields.iter().any(|item| owns_any(&item.borrow(), ids)),
        Value::Enum(_, _, cells) => cells.iter().any(|item| owns_any(&item.borrow(), ids)),
        Value::Array(items) | Value::List(items) => !items.is_bytes() && items.cells().iter().any(|item| owns_any(&item.borrow(), ids)),
        Value::Map(entries) => entries.borrow().values().any(|(_, item)| owns_any(&item.borrow(), ids)),
        Value::Set(items) => items.borrow().values().any(|item| owns_any(item, ids)),
        Value::Ptr(inner) => owns_any(&inner.borrow(), ids),
        _ => false,
    }
}

/// `text` with every whole word `word` replaced by `with`.
pub(crate) fn replace_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    let is_name = |c: char| c.is_alphanumeric() || c == '_';
    while let Some(at) = rest.find(word) {
        let before = rest[..at].chars().next_back();
        let after = rest[at + word.len()..].chars().next();
        out.push_str(&rest[..at]);
        match before.is_some_and(is_name) || after.is_some_and(is_name) {
            true => out.push_str(word),
            false => out.push_str(with),
        }
        rest = &rest[at + word.len()..];
    }
    out.push_str(rest);
    out
}

/// The `shared` value a value is, or that a borrow looks at.
fn held_of(value: &Value) -> Option<Rc<Held>> {
    match value {
        Value::Shared(held) => Some(held.clone()),
        Value::Borrow(inner) => held_of(&inner.borrow()),
        _ => None,
    }
}

/// What a pointer, a borrow or a `shared` value points to.
fn behind(value: &Value) -> Option<Cell> {
    match value {
        Value::Ptr(inner) | Value::Borrow(inner) => Some(inner.clone()),
        Value::Shared(held) => Some(held.value.clone()),
        _ => None,
    }
}

/// A `StreamReader`: a file read through a buffer, a connection (`net`), the end of a pipe of
/// another program (`pipe`), or, with none of them, the input of the program.
#[derive(Debug)]
pub struct Reader {
    file: Option<FileBlock>,
    net: Option<NetReader>,
    pipe: Option<PipeIn>,
    /// The bytes given out so far: where an `InvalidText` lies. For a file it is where the
    /// reader stands, also after a `seek`.
    done: u64,
    /// A file `File.open` opened: `seek` moves it.
    seekable: bool,
}

impl Reader {
    fn is_stdin(&self) -> bool {
        self.file.is_none() && self.net.is_none() && self.pipe.is_none()
    }
}

/// The end of a pipe, or of a terminal, of a program `System.start` started, read as the input
/// of the program is (see `input.rs`): an async read that has to wait for it does not hold the
/// run, since a thread reads into its block while the fiber waits (issue 10).
pub struct PipeIn {
    input: crate::input::Input,
    /// The end is that of a terminal made for the program (`takeTerminalReader`).
    terminal: bool,
}

impl std::fmt::Debug for PipeIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PipeIn").field("terminal", &self.terminal).finish_non_exhaustive()
    }
}

/// The end of a pipe as a source of the input: EIO is its end on Linux and macOS, which Linux
/// gives on a terminal made for a program once no program holds it any more (2047); Windows
/// says the end of a pipe as its end, and 5 is another error there.
struct PipeSource(std::fs::File);

impl Read for PipeSource {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        const EIO: i32 = 5;
        match self.0.read(into) {
            Err(error) if cfg!(unix) && error.raw_os_error() == Some(EIO) => Ok(0),
            other => other,
        }
    }
}

/// The file of a reader, read through a block of `STREAM_BUFFER` bytes, as `BufReader` reads
/// it, which `fill` adds one more read to (1735).
#[derive(Debug)]
pub struct FileBlock {
    file: std::fs::File,
    block: Vec<u8>,
    /// Where what has not been given out starts in `block`.
    at: usize,
    /// The reader `writer.openReader()` gave (2074): on Linux and macOS it shares the open file
    /// of its writer, so it reads at a place it keeps itself and leaves the file's own alone.
    place: Option<u64>,
}

impl FileBlock {
    fn new(file: std::fs::File) -> FileBlock {
        FileBlock { file, block: Vec::new(), at: 0, place: None }
    }

    /// One read into the block from `held` on.
    fn take_at(&mut self, held: usize) -> std::io::Result<usize> {
        let mut block = std::mem::take(&mut self.block);
        let read = self.take(&mut block[held..]);
        self.block = block;
        read
    }

    /// One read of the system.
    fn take(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        match self.place {
            Some(at) => {
                let count = crate::sys::read_at(&self.file, into, at)?;
                self.place = Some(at + count as u64);
                Ok(count)
            }
            None => self.file.read(into),
        }
    }

    fn get_ref(&self) -> &std::fs::File {
        &self.file
    }

    /// What the block holds and has not been given out.
    fn buffer(&self) -> &[u8] {
        &self.block[self.at..]
    }

    /// One more read behind what the block holds: how many bytes came, `0` at the end, or
    /// `None` when the block is full.
    fn more(&mut self) -> std::io::Result<Option<usize>> {
        self.block.drain(..self.at);
        self.at = 0;
        let held = self.block.len();
        if held >= STREAM_BUFFER {
            return Ok(None);
        }
        self.block.resize(STREAM_BUFFER, 0);
        let read = loop {
            match self.take_at(held) {
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                other => break other,
            }
        };
        self.block.truncate(held + *read.as_ref().unwrap_or(&0));
        read.map(Some)
    }
}

impl Read for FileBlock {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        // A read as large as the block, with the block empty, goes straight into `out`.
        if self.at == self.block.len() && out.len() >= STREAM_BUFFER {
            return self.take(out);
        }
        let held = self.fill_buf()?;
        let count = held.len().min(out.len());
        out[..count].copy_from_slice(&held[..count]);
        self.consume(count);
        Ok(count)
    }
}

impl BufRead for FileBlock {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.at == self.block.len() {
            self.block.resize(STREAM_BUFFER, 0);
            self.at = 0;
            let count = loop {
                match self.take_at(0) {
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(error) => {
                        self.block.clear();
                        return Err(error);
                    }
                    Ok(count) => break count,
                }
            };
            self.block.truncate(count);
        }
        Ok(&self.block[self.at..])
    }

    fn consume(&mut self, count: usize) {
        self.at = (self.at + count).min(self.block.len());
    }
}

/// Only `SeekFrom::Start` is asked for: what the block holds is let go.
impl std::io::Seek for FileBlock {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.block.clear();
        self.at = 0;
        match (&mut self.place, to) {
            (Some(place), std::io::SeekFrom::Start(at)) => {
                *place = at;
                Ok(at)
            }
            _ => self.file.seek(to),
        }
    }
}

/// The reader of a connection (`conn.reader(limit)`). What has come and has not been given
/// out stays in `block` until a read can take all it needs, so a cancel loses nothing.
#[derive(Debug)]
pub struct NetReader {
    stream: Rc<std::net::TcpStream>,
    block: Vec<u8>,
    /// Where what has not been given out starts in `block`.
    at: usize,
    /// The other side has let the connection go.
    ended: bool,
    /// The longest line, or text, it gives.
    limit: usize,
    /// It met a longer one: every later read gives `LineTooLong`.
    too_long: bool,
}

impl NetReader {
    /// What a read can do with what the block holds: `None` when it needs more to come,
    /// `Some(None)` when the line or the text is longer than the limit, and `Some(Some(n))`
    /// when it takes the first `n` bytes. `want`: the size of the buffer of `readBytes` and
    /// `readSome`.
    fn ready(&self, call: StreamCall, want: usize) -> Option<Option<usize>> {
        if self.too_long {
            return Some(None);
        }
        let rest = &self.block[self.at..];
        let held = rest.len();
        let fits = |content: usize, taken: usize| Some(if content > self.limit { None } else { Some(taken) });
        match call {
            StreamCall::ReadLine | StreamCall::ReadLineBytes => match rest.iter().position(|byte| *byte == b'\n') {
                Some(end) => fits(end - usize::from(end > 0 && rest[end - 1] == b'\r'), end + 1),
                // A line of `limit` bytes may still end with `\r\n`.
                None if held > self.limit.saturating_add(1) => Some(None),
                None if self.ended => fits(held, held),
                None => None,
            },
            StreamCall::ReadText if held > self.limit => Some(None),
            StreamCall::ReadText => self.ended.then_some(Some(held)),
            StreamCall::ReadBytes if held >= want || self.ended => Some(Some(held.min(want))),
            StreamCall::ReadSome if held > 0 || self.ended || want == 0 => Some(Some(held.min(want))),
            _ => None,
        }
    }
}

#[derive(Debug)]
enum Sink {
    /// `None` once it is closed.
    File(Option<std::fs::File>),
    Stdout,
    Stderr,
}

/// A `StreamWriter`. Into a file, what is written waits in a buffer; `Stdout` writes where
/// `print` writes, and `Stderr` where `printError` does.
#[derive(Debug)]
pub struct Writer {
    sink: Sink,
    buffer: Vec<u8>,
    /// The first error writing met: every later call gives it again.
    failed: Option<Value>,
    /// A file `File.create` or `File.openWrite` opened: `seek` moves it.
    seekable: bool,
    /// The input of another program: it cannot be put on the disk, nor given a length.
    pipe: bool,
    /// A file opened to be read too (`File.openUpdate`, `File.openTemp`): `openReader` gives a
    /// reader of it (2074).
    both: bool,
}

/// A writer that ends without `close` (in a field, a list, after an exit through `try`)
/// writes its buffer and loses the error, if one comes.
impl Drop for Writer {
    fn drop(&mut self) {
        if let Sink::File(Some(file)) = &mut self.sink {
            if self.failed.is_none() && !ENDING.with(Flag::get) {
                let _ = file.write_all(&self.buffer);
            }
        }
    }
}

/// `reader.lines()`: where it reads from, and whether it has met the end or an error.
#[derive(Debug)]
pub struct Lines {
    reader: Rc<RefCell<Reader>>,
    done: bool,
}

/// Where an iterator over a text is.
#[derive(Debug)]
pub struct Cursor {
    kind: TextIter,
    text: Rc<String>,
    /// The byte the next part starts at.
    at: usize,
    /// What `split` splits at.
    separator: Rc<str>,
    /// `split` has given its last part.
    done: bool,
}

impl Cursor {
    /// The next part, as compiled code finds it too.
    fn next(&mut self) -> Option<Value> {
        let text = self.text.clone();
        let rest = &text[self.at.min(text.len())..];
        match self.kind {
            TextIter::Chars => {
                let found = rest.chars().next()?;
                self.at += found.len_utf8();
                Some(Value::Char(found))
            }
            TextIter::Split => {
                if self.done {
                    return None;
                }
                let part = match rest.find(&*self.separator) {
                    Some(end) => {
                        self.at += end + self.separator.len();
                        &rest[..end]
                    }
                    None => {
                        self.done = true;
                        rest
                    }
                };
                Some(Value::Str(part.to_string().into()))
            }
            TextIter::SplitWhitespace => {
                let start = rest.find(|found: char| !found.is_whitespace())?;
                let word = &rest[start..];
                let end = word.find(char::is_whitespace).unwrap_or(word.len());
                self.at += start + end;
                Some(Value::Str(word[..end].to_string().into()))
            }
            // A line ends at `\n`, and a `\r` right before it is not part of the line.
            TextIter::Lines => {
                if rest.is_empty() {
                    return None;
                }
                let line = match rest.find('\n') {
                    Some(end) => {
                        self.at += end + 1;
                        rest[..end].strip_suffix('\r').unwrap_or(&rest[..end])
                    }
                    None => {
                        self.at = text.len();
                        rest
                    }
                };
                Some(Value::Str(line.to_string().into()))
            }
            TextIter::ReadLines => unreachable!("the lines of a reader are `Value::Lines`"),
        }
    }
}

/// What a text is searched for, as text: a character, a text, or one byte.
fn needle(value: &Value) -> Vec<u8> {
    match value {
        Value::Char(found) => found.to_string().into_bytes(),
        Value::Str(text) => text.as_bytes().to_vec(),
        Value::Int(_, byte) => vec![*byte as u8],
        _ => unreachable!("the checker lets only a character, a text or a byte be looked for"),
    }
}

/// Where `part` first (or last) lies in `text`, in bytes.
fn find_bytes(text: &[u8], part: &[u8], last: bool) -> Option<usize> {
    if part.len() > text.len() {
        return None;
    }
    let mut starts = 0..=text.len() - part.len();
    let at = |start: &usize| &text[*start..*start + part.len()] == part;
    if last { starts.rev().find(at) } else { starts.find(at) }
}

type Entries = Table<(Value, Cell)>;

/// The hash table behind `HashMap` and `HashSet`, built the way compiled code builds it, so
/// that a program prints the same in both: the entries lie one after the other in the order
/// they were added, and an entry that is removed is replaced by the last one. The language
/// promises no order; this is only what falls out of the table.
#[derive(Debug)]
pub struct Table<V> {
    keys: Vec<Key>,
    held: Vec<V>,
    index: HashMap<Key, usize>,
}

impl<V> Table<V> {
    fn new() -> Table<V> {
        Table { keys: Vec::new(), held: Vec::new(), index: HashMap::new() }
    }

    /// A table of the same keys in the same order, holding `held`, one for each entry in order.
    fn with_held<W>(&self, held: Vec<W>) -> Table<W> {
        Table { keys: self.keys.clone(), held, index: self.index.clone() }
    }

    fn len(&self) -> usize {
        self.keys.len()
    }

    fn clear(&mut self) {
        self.keys.clear();
        self.held.clear();
        self.index.clear();
    }

    fn get(&self, key: &Key) -> Option<&V> {
        self.index.get(key).map(|at| &self.held[*at])
    }

    fn contains_key(&self, key: &Key) -> bool {
        self.index.contains_key(key)
    }

    /// Puts the value under the key; gives what was there before, if anything.
    fn insert(&mut self, key: Key, value: V) -> Option<V> {
        if let Some(at) = self.index.get(&key) {
            return Some(std::mem::replace(&mut self.held[*at], value));
        }
        self.index.insert(key.clone(), self.keys.len());
        self.keys.push(key);
        self.held.push(value);
        None
    }

    /// Takes the entry out; the last entry moves into its place.
    fn remove(&mut self, key: &Key) -> Option<V> {
        let at = self.index.remove(key)?;
        self.keys.swap_remove(at);
        let value = self.held.swap_remove(at);
        if let Some(moved) = self.keys.get(at) {
            self.index.insert(moved.clone(), at);
        }
        Some(value)
    }

    fn keys(&self) -> std::slice::Iter<'_, Key> {
        self.keys.iter()
    }

    fn values(&self) -> std::slice::Iter<'_, V> {
        self.held.iter()
    }
}

/// A key of a `HashMap` or an item of a `HashSet`: an integer, a `bool`, text, or a struct
/// or an enum made of such parts (an enum starts with the position of its variant).
///
/// The parts are one list, those of a struct or an enum inside it between `Begin` and `End`,
/// so that a key is made, hashed, compared and let go of by loops however deep the value is
/// (choice 1820). It is in the order a tree of parts would be: `End` is below every part, as
/// a list of parts is below a longer one that starts with the same, and `Begin` above every
/// part that is not a struct or an enum.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    /// The end of the parts of a struct or an enum inside another.
    End,
    Null,
    Bool(bool),
    Int(i128),
    /// A fractional number in its total order (see `float_key`). Never the key of a map:
    /// it is what `equals` and `compare` look at.
    Float(i64),
    Str(Rc<String>),
    /// The start of the parts of a struct or an enum inside another.
    Begin,
    Parts(Vec<Key>),
}

/// What `Interp::show` has left to write, the next last: text as it is, a value, or a part
/// of one, read when its turn comes.
enum Writing<'a> {
    Text(&'a str),
    /// The value and whether it is inside another.
    Value(Value, bool),
    Part(Cell),
}

/// The parts of a value for `Interp::show`, `separator` between them, the last first.
fn between<'a>(parts: impl Iterator<Item = Cell>, separator: &'a str) -> Vec<Writing<'a>> {
    let mut list = Vec::new();
    for part in parts {
        if !list.is_empty() {
            list.push(Writing::Text(separator));
        }
        list.push(Writing::Part(part));
    }
    list.reverse();
    list
}

/// A value `Interp::cloned` is making: what it is, what it is copied from, and the copies of
/// its parts made so far.
struct Copying {
    kind: CopyOf,
    from: CopyFrom,
    made: Vec<Cell>,
}

enum CopyOf {
    Struct(Rc<str>),
    Enum(Rc<str>, usize),
    Array,
    List,
    Map(Rc<RefCell<Entries>>),
    Set(Rc<RefCell<Table<Value>>>),
    Ptr,
}

enum CopyFrom {
    Fields(Rc<Fields>),
    Cells(Rc<Vec<Cell>>),
    Items(Rc<Items>),
    /// The keys and values of a map, one after the other.
    Entries(Vec<(Value, Cell)>),
    Values(Vec<Value>),
}

impl CopyFrom {
    /// The part at `at` as it is now; `None` past the last.
    fn part(&self, at: usize) -> Option<Value> {
        match self {
            CopyFrom::Fields(fields) => fields.cells.get(at).map(|part| part.borrow().clone()),
            CopyFrom::Cells(cells) => cells.get(at).map(|part| part.borrow().clone()),
            CopyFrom::Items(items) => items.cells().get(at).map(|part| part.borrow().clone()),
            CopyFrom::Entries(entries) => entries.get(at / 2).map(|(key, item)| match at % 2 {
                0 => key.clone(),
                _ => item.borrow().clone(),
            }),
            CopyFrom::Values(values) => values.get(at).cloned(),
        }
    }
}

impl Copying {
    /// The copy, its parts all made.
    fn finish(self) -> Value {
        let made = self.made;
        match self.kind {
            CopyOf::Struct(name) => Value::Struct(name, Fields::plain(made)),
            CopyOf::Enum(name, index) => Value::Enum(name, index, Rc::new(made)),
            CopyOf::Array => Value::Array(Items::of(made)),
            CopyOf::List => Value::List(Items::of(made)),
            CopyOf::Map(entries) => {
                let mut copies = Vec::with_capacity(made.len() / 2);
                let mut parts = made.into_iter();
                while let (Some(key), Some(item)) = (parts.next(), parts.next()) {
                    copies.push((taken(key), item));
                }
                let table = entries.borrow().with_held(copies);
                Value::Map(Rc::new(RefCell::new(table)))
            }
            CopyOf::Set(items) => {
                let copies = made.into_iter().map(taken).collect();
                let table = items.borrow().with_held(copies);
                Value::Set(Rc::new(RefCell::new(table)))
            }
            CopyOf::Ptr => Value::Ptr(made.into_iter().next().expect("what it points to")),
        }
    }
}

/// Whether a value is copied as it is: it owns nothing, and its copy is the value itself.
fn copied_as_it_is(value: &Value) -> bool {
    matches!(value, Value::Int(..) | Value::Float(..) | Value::Bool(_) | Value::Char(_) | Value::Str(_) | Value::Null)
}

/// The copy that `Interp::cloned` makes of a struct, an enum, a list or an array whose parts
/// are all copied as they are, made without its list; `None` for any other. A struct or an
/// enum with a `clone` of its own never comes here.
fn flat_copy(value: &Value) -> Option<Value> {
    let copies = |cells: &[Cell]| -> Option<Vec<Cell>> {
        let mut made = Vec::with_capacity(cells.len());
        for part in cells {
            let part = part.borrow();
            if !copied_as_it_is(&part) {
                return None;
            }
            made.push(cell(part.clone()));
        }
        Some(made)
    };
    Some(match value {
        Value::Struct(name, fields) => Value::Struct(name.clone(), Fields::plain(copies(&fields.cells)?)),
        Value::Enum(name, index, fields) => Value::Enum(name.clone(), *index, Rc::new(copies(fields)?)),
        Value::Array(items) => Value::Array(items.copy().map_or_else(|| copies(&items.cells()).map(Items::of), Some)?),
        Value::List(items) => Value::List(items.copy().map_or_else(|| copies(&items.cells()).map(Items::of), Some)?),
        _ => return None,
    })
}

/// The value of a cell no other place holds.
fn taken(part: Cell) -> Value {
    Rc::try_unwrap(part).map(RefCell::into_inner).unwrap_or_else(|part| part.borrow().clone())
}

/// The total order of `equals` and `compare`: every `NaN` is one value, below every other;
/// `-0.0` is `0.0`; the rest are in the order of the numbers. The bits of a positive number
/// already sort as the number does; those of a negative one sort the other way round.
fn float_key(value: f64) -> i64 {
    if value.is_nan() {
        return i64::MIN;
    }
    let bits = (value + 0.0).to_bits() as i64;
    if bits < 0 {
        bits ^ i64::MAX
    } else {
        bits
    }
}

/// How a fractional number is written: the fewest digits that read back as the same
/// number, and of those the nearest, a tie going to the even digit (choice 496), laid out as
/// JavaScript does it (`0.1`, `100`, `1.5e+21`, `1e-7`). `float` reads back as a `float`.
/// The compiled code finds the same digits with Dragonbox (`shortest.rs`).
pub fn show_float(value: f64, ty: FloatTy) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let written = match ty {
        FloatTy::Float => fewest_digits(value as f32),
        FloatTy::Double => fewest_digits(value),
    };
    let (mantissa, exponent) = written.split_once('e').expect("written with an exponent");
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let point = exponent.parse::<i32>().expect("a number") + 1;
    let count = digits.len() as i32;
    let body = if count <= point && point <= 21 {
        format!("{digits}{}", "0".repeat((point - count) as usize))
    } else if 0 < point && point <= 21 {
        format!("{}.{}", &digits[..point as usize], &digits[point as usize..])
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let rest = if count > 1 { format!(".{}", &digits[1..]) } else { String::new() };
        let sign = if point - 1 < 0 { '-' } else { '+' };
        format!("{}{rest}e{sign}{}", &digits[..1], (point - 1).abs())
    };
    if negative {
        format!("-{body}")
    } else {
        body
    }
}

/// The fewest digits of a number, written with an exponent (`1.25e-1`). Rust's `{:e}` finds
/// how many; of the numbers with that many digits it gives one that reads back, but in a tie
/// between two it takes the larger. The number correctly rounded to that many digits
/// (`{:.*e}` rounds a tie to the even digit) is the nearest, and is taken when it reads back;
/// it does not only next to a power of two, where the number below is nearer.
fn fewest_digits<T: std::fmt::LowerExp + std::str::FromStr + PartialEq>(value: T) -> String {
    let shortest = format!("{value:e}");
    let count = shortest.split('e').next().expect("a mantissa").bytes().filter(u8::is_ascii_digit).count();
    let rounded = format!("{value:.*e}", count - 1);
    match rounded.parse::<T>() {
        Ok(back) if back == value => rounded,
        _ => shortest,
    }
}

/// A fractional number written in the program, read in its type.
fn float_literal(text: &str, ty: FloatTy) -> f64 {
    match ty {
        FloatTy::Float => text.parse::<f32>().expect("the lexer read it") as f64,
        FloatTy::Double => text.parse::<f64>().expect("the lexer read it"),
    }
}

fn key_of(value: &Value) -> Key {
    // A key of one part, and a struct or an enum whose fields are all of one part, are made
    // here: most keys are, and the walk below makes a list for each and copies every field.
    if let Some(key) = leaf_key(value) {
        return key;
    }
    if let Some(key) = flat_key(value) {
        return key;
    }
    if let Value::Borrow(inner) = value {
        let inner = inner.borrow();
        if let Some(key) = leaf_key(&inner).or_else(|| flat_key(&inner)) {
            return key;
        }
    }
    let value = behind_pointers(value.clone());
    let mut parts = Vec::new();
    // The fields still to be gone over, the next last; `None` is the end of a struct or an enum.
    let mut left: Vec<Option<Cell>> = Vec::new();
    if !open_parts(&value, &mut parts, &mut left) {
        return part_key(&value);
    }
    while let Some(next) = left.pop() {
        let Some(field) = next else {
            parts.push(Key::End);
            continue;
        };
        let value = behind_pointers(field.borrow().clone());
        let at = parts.len();
        parts.push(Key::Begin);
        left.push(None);
        if !open_parts(&value, &mut parts, &mut left) {
            left.pop();
            parts[at] = part_key(&value);
        }
    }
    Key::Parts(parts)
}

/// The key of a value that is not made of parts; `None` for any other.
fn leaf_key(value: &Value) -> Option<Key> {
    Some(match value {
        Value::Bool(value) => Key::Bool(*value),
        Value::Int(_, value) => Key::Int(*value),
        Value::Char(value) => Key::Int(*value as i128),
        Value::Float(_, value) => Key::Float(float_key(*value)),
        Value::Str(text) => Key::Str(text.clone()),
        Value::Null => Key::Null,
        _ => return None,
    })
}

/// The key of a struct or an enum whose fields are all of one part, or of a list whose items
/// are (choice 1853: a list of bytes is a key, looked up by a slice), as the walk of `key_of`
/// makes it; `None` for any other.
fn flat_key(value: &Value) -> Option<Key> {
    let list;
    let (index, fields): (Option<usize>, &[Cell]) = match value {
        Value::List(items) | Value::Array(items) | Value::Slice(items) if items.is_bytes() => return Some(Key::Parts(items.values().iter().map(part_key).collect())),
        Value::Struct(_, fields) => (None, &fields.cells),
        Value::Enum(_, index, fields) => (Some(*index), fields),
        Value::List(items) => {
            list = items.cells();
            (None, &list[..])
        }
        Value::Array(items) | Value::Slice(items) => {
            list = items.cells();
            (None, &list[..])
        }
        Value::Bytes(text, start, end) => return Some(Key::Parts(text.as_bytes()[*start..*end].iter().map(|byte| Key::Int(i128::from(*byte))).collect())),
        _ => return None,
    };
    let mut parts = Vec::with_capacity(fields.len() + 1);
    if let Some(index) = index {
        parts.push(Key::Int(index as i128));
    }
    for field in fields {
        parts.push(leaf_key(&field.borrow())?);
    }
    Some(Key::Parts(parts))
}

/// The value a key is made of, behind any pointers and borrows.
fn behind_pointers(mut value: Value) -> Value {
    while let Value::Ptr(inner) | Value::Borrow(inner) = &value {
        let inner = inner.borrow().clone();
        value = inner;
    }
    value
}

/// Of a struct or an enum, puts the position of the variant with the parts and the fields on
/// the list to be gone over, the first last; whether the value has fields.
fn open_parts(value: &Value, parts: &mut Vec<Key>, left: &mut Vec<Option<Cell>>) -> bool {
    let list;
    let fields: &[Cell] = match value {
        Value::Struct(_, fields) => &fields.cells,
        Value::Enum(_, index, fields) => {
            parts.push(Key::Int(*index as i128));
            fields
        }
        // Numbers kept as their bytes are the parts, each its own key.
        Value::List(items) | Value::Array(items) | Value::Slice(items) if items.is_bytes() => {
            parts.extend(items.values().iter().map(part_key));
            return true;
        }
        // The items of a list are its parts, as the fields of a struct are.
        Value::List(items) => {
            list = items.cells();
            &list[..]
        }
        Value::Array(items) | Value::Slice(items) => {
            list = items.cells();
            &list[..]
        }
        Value::Bytes(text, start, end) => {
            parts.extend(text.as_bytes()[*start..*end].iter().map(|byte| Key::Int(i128::from(*byte))));
            return true;
        }
        _ => return false,
    };
    left.extend(fields.iter().rev().cloned().map(Some));
    true
}

/// The key of a value that is not made of parts.
fn part_key(value: &Value) -> Key {
    leaf_key(value).unwrap_or_else(|| unreachable!("the checker only lets `IHashable` values be keys"))
}

/// `map.add(key, value)`: a key that is already there is a mistake, not a silent overwrite.
/// The key comes back when it is; it is written into the panic only then, as compiled code
/// does (`sg_fail_*`), and not at every `add`.
fn map_add(entries: &mut Entries, key: Value, value: Value) -> Result<(), Value> {
    let under = key_of(&key);
    if entries.contains_key(&under) {
        return Err(key);
    }
    entries.insert(under, (key, cell(value)));
    Ok(())
}

/// The panic of a `map.add` whose key is already there, the key written as `shown`.
fn already_in_map(shown: &str, span: Span) -> Diag {
    Diag::panic(span, format!("key {shown} is already in the map")).as_written()
        .note("to change what is kept under a key, write `map[key] = value`")
}

/// `IoError.HostNotFound`: the host could not be found, or the address is not `host:port`.
fn io_host_not_found() -> Value {
    Value::Enum("std.IoError".into(), 10, Rc::new(Vec::new()))
}

/// `IoError.LineTooLong`: the reader of a connection met a line, or a text, longer than its
/// limit.
fn io_line_too_long() -> Value {
    Value::Enum("std.IoError".into(), 11, Rc::new(Vec::new()))
}

/// `IoError.NotAFile`: `File.openRegular` met a pipe, a device or a socket (1873).
fn io_not_a_file() -> Value {
    Value::Enum("std.IoError".into(), 20, Rc::new(Vec::new()))
}

/// `IoError.TooLong`: `fill` on a reader whose block holds its limit already.
fn io_too_long() -> Value {
    Value::Enum("std.IoError".into(), 18, Rc::new(Vec::new()))
}

/// `IoError.Cancelled(Cancelled { })`
fn io_cancelled() -> Value {
    Value::Enum("std.IoError".into(), 6, Rc::new(vec![cell(cancelled())]))
}

/// Whether `compareExchange` finds the value it expects: the same bits, as C compares them, so
/// `-0.0` is not `0.0` and a NaN may be itself.
fn same_bits(found: &Value, expected: &Value) -> bool {
    match (found, expected) {
        (Value::Float(FloatTy::Float, a), Value::Float(_, b)) => (*a as f32).to_bits() == (*b as f32).to_bits(),
        (Value::Float(_, a), Value::Float(_, b)) => a.to_bits() == b.to_bits(),
        (Value::Int(_, a), Value::Int(_, b)) => a == b,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (found, expected) => raw_of(found).addr == raw_of(expected).addr,
    }
}

fn ok(value: Value) -> Value {
    Value::Enum("Result".into(), 0, Rc::new(vec![cell(value)]))
}

fn failed(cause: Value) -> Value {
    Value::Enum("Result".into(), 1, Rc::new(vec![cell(cause)]))
}

/// How many values a variant of `IoError` carries as it is written: what lies after them is the
/// path the call that failed was given, or its two paths (choices 2443 to 2446).
pub(crate) fn io_written(variant: usize) -> usize {
    usize::from(matches!(variant, 4..=6))
}

/// The `IoError` `cause` with `paths` named in it, unless it names a path already. An empty path
/// is not named: `not found`, not `: not found`.
fn io_named(cause: Value, paths: &[Rc<String>]) -> Value {
    let unnamed = paths.is_empty() || (paths.len() == 1 && paths[0].is_empty());
    match cause {
        Value::Enum(name, variant, fields) if &*name == "std.IoError" && fields.len() == io_written(variant) && !unnamed => {
            let mut fields: Vec<Cell> = fields.iter().map(|field| cell(field.borrow().clone())).collect();
            fields.extend(paths.iter().map(|path| cell(Value::Str(path.clone()))));
            Value::Enum(name, variant, Rc::new(fields))
        }
        other => other,
    }
}

/// A `Result` that failed with an `IoError`, with `paths` named in the error.
fn failed_at(result: Value, paths: &[Rc<String>]) -> Value {
    match result {
        Value::Enum(name, 1, fields) if &*name == "Result" && !paths.is_empty() => {
            let cause = fields[0].borrow().clone();
            failed(io_named(cause, paths))
        }
        other => other,
    }
}

/// The paths an `IoError` names, after the values its variant carries.
fn io_paths(fields: &[Cell], variant: usize) -> Vec<String> {
    fields.iter().skip(io_written(variant)).filter_map(|field| match &*field.borrow() {
        Value::Str(path) => Some(path.to_string()),
        _ => None,
    }).collect()
}

/// The `IoError` for what the system said, its variant told by the code (`sys::io_kind`).
fn io_cause(error: Option<&std::io::Error>, code: Option<i32>) -> Value {
    let variant = |at: usize, fields: Vec<Value>| Value::Enum("std.IoError".into(), at, Rc::new(fields.into_iter().map(cell).collect()));
    match code {
        Some(code) => match crate::sys::io_kind(code) {
            5 => variant(5, vec![Value::Int(IntTy::Int, code as i128)]),
            at => variant(at, Vec::new()),
        },
        // An argument std refuses before the system sees it (a line break for a batch file of
        // Windows): `InvalidInput`, as compiled code gives it.
        None if error.is_some_and(|error| error.kind() == std::io::ErrorKind::InvalidInput) => variant(15, Vec::new()),
        // An error that did not come from the system: EIO.
        None if error.is_some() => variant(5, vec![Value::Int(IntTy::Int, 5)]),
        None => Value::Void,
    }
}

trait InvalidText {
    fn invalid_text(self, at: u64) -> Value;
}

impl InvalidText for Value {
    /// `IoError.InvalidText(at)`
    fn invalid_text(self, at: u64) -> Value {
        Value::Enum("std.IoError".into(), 4, Rc::new(vec![cell(Value::Int(IntTy::Long, at as i128))]))
    }
}

/// Bytes read as text: `Ok`, or `InvalidText` with the place of the first bad byte, counted
/// from `at`.
fn text_read(bytes: Vec<u8>, at: u64) -> Value {
    match String::from_utf8(bytes) {
        Ok(text) => ok(Value::Str(Rc::new(text))),
        Err(error) => failed(io_cause(None, None).invalid_text(at + error.utf8_error().valid_up_to() as u64)),
    }
}

/// `Ok` with the text the bytes write, or a `TextError` at the first byte that is not UTF-8.
fn text_of_utf8(bytes: Vec<u8>) -> Value {
    match String::from_utf8(bytes) {
        Ok(text) => ok(Value::Str(Rc::new(text))),
        Err(error) => failed(text_error(error.utf8_error().valid_up_to())),
    }
}

/// `TextError { position }`
fn text_error(position: usize) -> Value {
    Value::Struct("std.TextError".into(), Fields::plain(vec![cell(Value::Int(IntTy::Nint, position as i128))]))
}

/// `System.status` and `System.readerStatus`: the kind, the size and the time of the last write
/// in nanoseconds since 1970, into the three fields.
fn status_fields(info: &std::fs::Metadata, fields: &Value) -> Value {
    let modified = info.modified().map(|time| match time.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => i128::try_from(after.as_nanos()).unwrap_or(i128::MAX),
        Err(before) => -i128::try_from(before.duration().as_nanos()).unwrap_or(i128::MAX),
    });
    let modified = modified.unwrap_or(0).clamp(i128::from(i64::MIN), i128::from(i64::MAX));
    let size = i128::from(info.len()).min(i128::from(i64::MAX));
    for (slot, value) in cells_of(fields).cells().iter().zip([i128::from(kind_code(&info.file_type())), size, modified, crate::sys::mode_of(info)]) {
        *slot.borrow_mut() = Value::Int(IntTy::Long, value);
    }
    ok(Value::Void)
}

/// The kind of a file as `System.list` and `System.status` give it: 0 a file, 1 a folder, 2 a
/// link, 3 anything else.
fn kind_code(kind: &std::fs::FileType) -> u8 {
    match () {
        _ if kind.is_file() => 0,
        _ if kind.is_dir() => 1,
        _ if kind.is_symlink() => 2,
        _ => 3,
    }
}

/// Writes the bytes into the file, which is made if it is not there; `append` keeps what
/// it holds and puts them after it.
fn write_file(path: &std::ffi::OsStr, bytes: &[u8], append: bool) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    match append {
        true => options.append(true).create(true),
        false => options.write(true).create(true).truncate(true),
    };
    options.open(path)?.write_all(bytes)
}

/// The type of the pointer `buffer.pointer()` gives, also when a cast is written around it.
fn arg_pointer_type(arg: &Expr) -> Ty {
    match &arg.kind {
        ExprKind::RawCast { expr, .. } => expr.ty.clone(),
        _ => arg.ty.clone(),
    }
}

/// The address a raw pointer holds; `null` is 0.
fn raw_of(value: &Value) -> RawPtr {
    match value {
        Value::Raw(pointer) => *pointer,
        Value::Null => RawPtr::NULL,
        _ => unreachable!("the checker gives a raw pointer here"),
    }
}

/// The value of type `ty` that lies at `addr`, which the caller has checked.
fn load(addr: usize, ty: &Ty, plain: &crate::raw::PlainTypes, span: Span) -> Result<Value, Diag> {
    load_in(addr, ty, plain, span, false)
}

/// As `load`; `union` says that the bytes are those of a union, read as one of its fields: a
/// pointer there is a number the program wrote (`raw::from_number`), and a panic names the
/// union, not raw memory.
fn load_in(addr: usize, ty: &Ty, plain: &crate::raw::PlainTypes, span: Span, union: bool) -> Result<Value, Diag> {
    let holder = if union { "the union" } else { "raw memory" };
    // SAFETY: the caller checked that the bytes of a value of `ty` lie at `addr`, or the
    // pointer came from outside, where the program says so with `unsafe`.
    unsafe {
        let at = addr as *const u8;
        Ok(match ty {
            Ty::Atomic(inner) => return load_in(addr, inner, plain, span, union),
            Ty::Int(int) => Value::Int(*int, raw::read_int(addr, *int)),
            Ty::Float(FloatTy::Float) => Value::Float(FloatTy::Float, float_from_bits(at.cast::<u32>().read_unaligned())),
            Ty::Float(FloatTy::Double) => Value::Float(FloatTy::Double, at.cast::<f64>().read_unaligned()),
            // A `bool` is 0 or 1, as `fromBytes` says; C would take another byte as either (#42).
            Ty::Bool => match at.read() {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                byte => return Err(Diag::panic(span, format!("{holder} holds {byte} where a `bool` is read, and a `bool` is 0 or 1"))),
            },
            Ty::Char => {
                let code = at.cast::<u32>().read_unaligned();
                let Some(found) = char::from_u32(code) else {
                    return Err(Diag::panic(span, format!("{holder} holds {code} where a `char` is read, and no character has that code")));
                };
                Value::Char(found)
            }
            Ty::Raw(_) => {
                let address = at.cast::<usize>().read_unaligned();
                Value::Raw(match union {
                    true => raw::from_number(address),
                    false => RawPtr { addr: address, block: raw::block_at(address).or_else(|| token_at(address)) },
                })
            }
            Ty::CFunc(..) => Value::Raw(RawPtr { addr: at.cast::<usize>().read_unaligned(), block: None }),
            Ty::Array(item, length) | Ty::Vector(item, length) => {
                let (size, _) = raw::layout(item, plain);
                let items = (0..*length).map(|at| load_in(addr + at * size, item, plain, span, union)).collect::<Result<Vec<Value>, Diag>>()?;
                Value::Array(Items::of_values(items))
            }
            // A union is kept as its bytes, which each read of a field takes as that field.
            Ty::Struct(name) if plain[name].union => {
                let (size, _) = raw::layout(ty, plain);
                union_value(name, &bytes_at(addr, size))
            }
            Ty::Struct(name) => {
                let decl = &plain[name];
                let fields = decl
                    .fields
                    .iter()
                    .zip(raw::places(name, plain))
                    .map(|(field, place)| match place {
                        raw::Place::Bytes(at) => load_in(addr + at, field, plain, span, union).map(cell),
                        raw::Place::Bits { at, width } => Ok(cell(load_bits(addr, at, width, field))),
                    })
                    .collect::<Result<Vec<Cell>, Diag>>()?;
                Value::Struct(name.as_str().into(), Fields::plain(fields))
            }
            other => unreachable!("raw memory holds plain data, not `{other}`"),
        })
    }
}

/// A pointer written into a union is a number from then on: kept for `raw::from_number`.
fn remember_pointer(value: &Value) {
    if let Value::Raw(pointer) = strip(value.clone()) {
        raw::remember(pointer);
    }
}

/// `raw::TOKEN` for the address of a value `Memory.addressOf` gave that still lives: C gave it
/// back (the state of a callback), and it is no place of raw memory.
fn token_at(addr: usize) -> Option<u64> {
    ADDRESSES.with(|given| given.borrow().get(&addr).is_some_and(|(held, _)| held.strong_count() > 0)).then_some(raw::TOKEN)
}

/// Writes `value`, of type `ty`, at `addr`, which the caller has checked.
fn store(addr: usize, ty: &Ty, value: &Value, plain: &crate::raw::PlainTypes) {
    let value = strip(value.clone());
    // SAFETY: as for `load`.
    unsafe {
        let at = addr as *mut u8;
        match (ty, &value) {
            (Ty::Atomic(inner), _) => store(addr, inner, &value, plain),
            (Ty::Int(int), Value::Int(_, number)) => raw::write_int(addr, *int, *number),
            (Ty::Float(FloatTy::Float), Value::Float(_, number)) => at.cast::<u32>().write_unaligned(float_to_bits(*number)),
            (Ty::Float(FloatTy::Double), Value::Float(_, number)) => at.cast::<f64>().write_unaligned(*number),
            (Ty::Bool, Value::Bool(truth)) => at.write(u8::from(*truth)),
            (Ty::Char, Value::Char(found)) => at.cast::<u32>().write_unaligned(*found as u32),
            (Ty::Raw(_) | Ty::CFunc(..), pointer) => at.cast::<usize>().write_unaligned(raw_of(pointer).addr),
            (Ty::Array(item, _) | Ty::Vector(item, _), Value::Array(items)) => {
                let (size, _) = raw::layout(item, plain);
                // Bytes lie in the store as they lie in raw memory.
                let laid = items.bytes(|kind, bytes| match kind.size() == size {
                    true => std::ptr::copy(bytes.as_ptr(), at, bytes.len()),
                    false => {
                        for (position, held) in bytes.chunks_exact(kind.size()).enumerate() {
                            store(addr + position * size, item, &kind.read(held), plain);
                        }
                    }
                });
                if laid.is_none() {
                    for (position, held) in items.cells().iter().enumerate() {
                        store(addr + position * size, item, &held.borrow(), plain);
                    }
                }
            }
            (Ty::Struct(name), Value::Struct(_, fields)) if plain[name].union => {
                let bytes = union_bytes(fields);
                std::ptr::copy(bytes.as_ptr(), at, bytes.len());
            }
            (Ty::Struct(name), Value::Struct(_, fields)) => {
                for ((field, place), held) in plain[name].fields.iter().zip(raw::places(name, plain)).zip(fields.iter()) {
                    match place {
                        raw::Place::Bytes(at) => store(addr + at, field, &held.borrow(), plain),
                        raw::Place::Bits { at, width } => store_bits(addr, at, width, &held.borrow()),
                    }
                }
            }
            (other, _) => unreachable!("raw memory holds plain data, not `{other}`"),
        }
    }
}

/// A window of `Memory.viewRef`: cells of its own, kept in step with the raw memory under it.
/// What the program wrote into a cell goes to the memory before raw memory is reached again, and
/// what was written into the memory comes back into the cells after; each side writes only the
/// items it changed. `memory` and `cells` are the bytes of each side at the last step.
struct Window {
    items: Rc<Items>,
    at: RawPtr,
    item: Ty,
    memory: Vec<u8>,
    cells: Vec<u8>,
}

thread_local! {
    /// The windows of `Memory.viewRef` of this thread that may still be used.
    static WINDOWS: RefCell<Vec<Window>> = const { RefCell::new(Vec::new()) };
}

/// The bytes of `value`, of type `ty`, as they would lie in raw memory, padding as zero.
fn bytes_of(value: &Value, ty: &Ty, plain: &crate::raw::PlainTypes) -> Vec<u8> {
    let (size, _) = raw::layout(ty, plain);
    let mut room = vec![0u8; size.max(1)];
    store(room.as_mut_ptr() as usize, ty, value, plain);
    room.truncate(size);
    room
}

/// The `count` bytes at `addr`.
fn bytes_at(addr: usize, count: usize) -> Vec<u8> {
    // SAFETY: the caller checked that the bytes are there.
    unsafe { std::slice::from_raw_parts(addr as *const u8, count) }.to_vec()
}

/// Why `Memory.free` or `Memory.reallocate` (`call`) could not give back a block, given
/// through a `ty`.
fn free_error(call: &str, why: raw::FreeError, ty: &Ty) -> String {
    match why {
        raw::FreeError::Twice => format!("`{call}` is given memory that was given back already"),
        raw::FreeError::Moved => format!("`{call}` is given a pointer from before `Memory.reallocate`, which gave a new one for what the block held"),
        raw::FreeError::Inside => format!("`{call}` is given an address inside a block, not the one `Memory.allocate` gave"),
        raw::FreeError::Token => format!("`{call}` is given the address `Memory.addressOf` gave, which is no block of raw memory"),
        raw::FreeError::Unknown => format!("`{call}` is given a pointer made from a number that is no address the interpreter knows"),
        raw::FreeError::Aligned { made } => format!(
            "`{call}` is given a block made for a type aligned to {} through a `{ty}`: a block is given back through a pointer to the type it was made for",
            match made {
                Some(made) => format!("{made} bytes"),
                None => "16 bytes or less".to_string(),
            }
        ),
    }
}

/// Raw memory reached through a pointer from before `Memory.reallocate`; `{verb}` says how.
const MOVED_NOTE: &str = "raw memory is {verb} through a pointer from before `Memory.reallocate`, which gave a new one for what the block held";

/// Writes what the program changed in a window into the memory under it, and lets go of the
/// windows nothing uses any more.
fn windows_out(plain: &crate::raw::PlainTypes) {
    WINDOWS.with(|windows| {
        let mut windows = windows.borrow_mut();
        for window in windows.iter_mut() {
            let (size, _) = raw::layout(&window.item, plain);
            for (position, held) in window.items.cells().iter().enumerate() {
                let now = bytes_of(&held.borrow(), &window.item, plain);
                let range = position * size..(position + 1) * size;
                if now != window.cells[range.clone()] {
                    let at = window.at.addr + position * size;
                    store(at, &window.item, &held.borrow(), plain);
                    window.cells[range.clone()].copy_from_slice(&now);
                    window.memory[range].copy_from_slice(&bytes_at(at, size));
                }
            }
        }
        // A window lives while its items or one of them is used: a place in raw memory lent is
        // a window of one item that only the borrow holds.
        windows.retain(|window| Rc::strong_count(&window.items) > 1 || window.items.cells().iter().any(|held| Rc::strong_count(held) > 1));
    });
}

/// Reads into the cells of each window what was written into the memory under it since. Only
/// a window over a block of `Memory.allocate` that is still live: memory C gave may be given back
/// without a word.
fn windows_in(plain: &crate::raw::PlainTypes, span: Span) -> Result<(), Diag> {
    WINDOWS.with(|windows| {
        let mut windows = windows.borrow_mut();
        windows.retain(|window| window.at.block.is_none() || raw::check(window.at, window.memory.len()).is_ok());
        for window in windows.iter_mut().filter(|window| window.at.block.is_some()) {
            let (size, _) = raw::layout(&window.item, plain);
            for (position, held) in window.items.cells().iter().enumerate() {
                let at = window.at.addr + position * size;
                let range = position * size..(position + 1) * size;
                let now = bytes_at(at, size);
                if now != window.memory[range.clone()] {
                    let value = load(at, &window.item, plain, span)?;
                    window.cells[range.clone()].copy_from_slice(&bytes_of(&value, &window.item, plain));
                    *held.borrow_mut() = value;
                    window.memory[range].copy_from_slice(&now);
                }
            }
        }
        Ok(())
    })
}

/// Where an item lies: its cell, or its place in a store of bytes.
enum Spot {
    Cell(Cell),
    Item(Rc<Items>, usize),
}

/// A place in raw memory: where it starts, the type of what lies there, and for a bit field
/// its bits from `at`.
struct RawSpot {
    at: RawPtr,
    ty: Ty,
    bits: Option<(usize, u32)>,
}

impl RawSpot {
    fn read(&self, plain: &crate::raw::PlainTypes, span: Span) -> Result<Value, Diag> {
        match self.bits {
            Some((at, width)) => Ok(load_bits(self.at.addr, at, width, &self.ty)),
            None => load(self.at.addr, &self.ty, plain, span),
        }
    }

    fn write(&self, value: &Value, plain: &crate::raw::PlainTypes) {
        match self.bits {
            Some((at, width)) => store_bits(self.at.addr, at, width, value),
            None => store(self.at.addr, &self.ty, value, plain),
        }
    }
}

/// The struct a value of this type is, behind pointers and borrows.
fn struct_name(ty: &Ty) -> Option<&str> {
    match ty {
        Ty::Read(inner) | Ty::Ref(inner) | Ty::Ptr(inner) | Ty::Shared(inner, _) => struct_name(inner),
        Ty::Struct(name) => Some(name),
        _ => None,
    }
}

/// A union with these bytes.
fn union_value(name: &str, bytes: &[u8]) -> Value {
    Value::Struct(name.into(), Fields::plain(vec![cell(Value::Array(Items::of_bytes(Kind::Int(IntTy::Byte), bytes.to_vec())))]))
}

/// The bytes of a union.
fn union_bytes(fields: &Fields) -> Vec<u8> {
    byte_values(&fields[0].borrow())
}

/// A panic when `value` does not fit a bit field of `width` bits; a `bool` always does.
fn fits_bits(value: &Value, width: u32, span: Span) -> Result<(), Diag> {
    let Value::Int(int, number) = strip(value.clone()) else { return Ok(()) };
    let (low, high) = if int.signed() { (-(1i128 << (width - 1)), (1i128 << (width - 1)) - 1) } else { (0, (1i128 << width) - 1) };
    if number < low || number > high {
        return Err(Diag::panic(span, format!("{number} does not fit in a bit field of {width} bit(s), which holds {low} to {high}")));
    }
    Ok(())
}

/// The byte at `addr`.
///
/// # Safety
/// The byte is there to read.
unsafe fn at_byte<'a>(addr: usize) -> &'a u8 {
    &*(addr as *const u8)
}

/// The bits of a bit field: `width` bits from bit `at` of the value at `addr`, as a value of
/// the field's type (an integer, signed when its type is, or a `bool`).
fn load_bits(addr: usize, at: usize, width: u32, ty: &Ty) -> Value {
    let mut word = 0u128;
    for (position, byte) in (at / 8..(at + width as usize).div_ceil(8)).enumerate() {
        // SAFETY: the caller checked that the bytes of the whole value are there.
        word |= (unsafe { *at_byte(addr + byte) } as u128) << (8 * position);
    }
    let bits = (word >> (at % 8)) & ((1u128 << width) - 1);
    match ty {
        Ty::Bool => Value::Bool(bits != 0),
        Ty::Int(int) if int.signed() && bits >> (width - 1) == 1 => Value::Int(*int, bits as i128 - (1i128 << width)),
        Ty::Int(int) => Value::Int(*int, bits as i128),
        other => unreachable!("a bit field is an integer or a `bool`, not `{other}`"),
    }
}

/// Writes `value` into the bits of a bit field, and leaves the bits around it as they are. The
/// value fits: the interpreter checks it where it is given.
fn store_bits(addr: usize, at: usize, width: u32, value: &Value) {
    let number = match strip(value.clone()) {
        Value::Bool(truth) => u128::from(truth),
        Value::Int(_, number) => number as u128,
        _ => unreachable!("a bit field holds an integer or a `bool`"),
    };
    let mask = ((1u128 << width) - 1) << (at % 8);
    let bytes = at / 8..(at + width as usize).div_ceil(8);
    let mut word = 0u128;
    for (position, byte) in bytes.clone().enumerate() {
        // SAFETY: as for `load_bits`.
        word |= (unsafe { *at_byte(addr + byte) } as u128) << (8 * position);
    }
    word = (word & !mask) | ((number << (at % 8)) & mask);
    for (position, byte) in bytes.enumerate() {
        // SAFETY: as for `load_bits`; the value is written where it lies.
        unsafe { ((addr + byte) as *mut u8).write((word >> (8 * position)) as u8) };
    }
}

fn cell(value: Value) -> Cell {
    Rc::new(RefCell::new(value))
}

/// The value behind any borrows.
fn strip(mut value: Value) -> Value {
    while let Value::Borrow(target) = value {
        value = target.borrow().clone();
    }
    value
}

/// The values with no name made since `mark` let go, newest first (choice 2351).
fn end_temps(frame: &mut Frame, mark: usize) {
    while frame.temps.len() > mark {
        drop(frame.temps.pop());
    }
}

/// The value behind any borrows, pointers and `shared` values.
fn owned(mut value: Value) -> Value {
    while let Some(target) = behind(&value) {
        value = target.borrow().clone();
    }
    value
}

/// A value read out of a variable or a field gets cells of its own, so that a copy of a
/// `ICopyable` struct can be changed without changing the original. What a `T*` owns stays
/// where it is: a pointer is only ever moved.
fn fresh(value: &Value) -> Value {
    let cells = |fields: &Rc<Vec<Cell>>| Rc::new(fields.iter().map(|field| cell(fresh(&field.borrow()))).collect());
    match value {
        // There is one value of an `IDisposable` type, however often it is read: it is disposed
        // of once, when the last place that holds it lets it go.
        Value::Struct(_, fields) if fields.disposed_as.is_some() => value.clone(),
        Value::Struct(name, fields) => Value::Struct(name.clone(), Fields::plain(fields.iter().map(|field| cell(fresh(&field.borrow()))).collect())),
        Value::Enum(name, index, fields) => Value::Enum(name.clone(), *index, cells(fields)),
        Value::Array(items) => Value::Array(items.copy().unwrap_or_else(|| Items::of(items.cells().iter().map(|item| cell(fresh(&item.borrow()))).collect()))),
        other => other.clone(),
    }
}

/// The named function an order is taken from (2438-2440), and whether each of the two it is
/// given is lent: an item that is not a borrow itself, a key it takes as `read`.
struct By<'a> {
    func: &'a Func,
    lend: [bool; 2],
}

/// The type of the items of a list, an array or a slice, behind borrows and pointers.
fn items_in(ty: &Ty) -> Option<&Ty> {
    let mut ty = ty.strip_borrow();
    loop {
        match ty {
            Ty::Ptr(inner) | Ty::Shared(inner, _) | Ty::Locked(inner) => ty = inner.strip_borrow(),
            Ty::List(item) | Ty::Array(item, _) | Ty::Slice(item) => return Some(item),
            _ => return None,
        }
    }
}

/// A list, an array or a slice as the cells of its items; text as its bytes, which a slice
/// only reads.
fn cells_of(value: &Value) -> Rc<Items> {
    match value {
        Value::List(items) => items.part(0, items.len()),
        Value::Array(items) | Value::Slice(items) => items.clone(),
        Value::Str(text) => Items::of_bytes(Kind::Int(IntTy::Byte), text.as_bytes().to_vec()),
        Value::Bytes(text, start, end) => Items::of_bytes(Kind::Int(IntTy::Byte), text.as_bytes()[*start..*end].to_vec()),
        _ => unreachable!("the checker only lets a slice look at items"),
    }
}

/// Puts a line that was read into the `string` or the `List<byte>` of `readLine` or
/// `readLineBytes`, which keeps its room; the bytes of a text were checked.
fn put_line(slot: &Cell, line: &[u8]) {
    let mut current = slot.borrow_mut();
    match &mut *current {
        Value::Str(text) => {
            let text = Rc::make_mut(text);
            text.clear();
            text.push_str(std::str::from_utf8(line).expect("the line was checked to be text"));
        }
        Value::List(items) => {
            items.clear();
            items.add_bytes(line);
        }
        _ => unreachable!("the checker makes the line a `string` or a `List<byte>`"),
    }
}

/// The cell of a byte read out of a text.
fn byte_cell(byte: u8) -> Cell {
    cell(Value::Int(IntTy::Byte, byte as i128))
}

/// The bytes a `read byte[]` looks at; those of a text without a cell for each.
fn byte_values(value: &Value) -> Vec<u8> {
    match value {
        Value::Bytes(text, start, end) => text.as_bytes()[*start..*end].to_vec(),
        Value::Str(text) => text.as_bytes().to_vec(),
        Value::List(items) | Value::Array(items) | Value::Slice(items) if items.is_bytes() => items.byte_values().expect("a store of bytes"),
        other => cells_of(other).cells().iter().map(|item| match &*item.borrow() {
            Value::Int(_, byte) => *byte as u8,
            _ => unreachable!("the checker makes the items bytes"),
        }).collect(),
    }
}

/// What a method of a list finds when it is called on an array or a slice: the same cells.
fn as_list(value: Value) -> Value {
    match value {
        // A store of bytes is the same store: what a method changes in it, it changes in the
        // array.
        Value::Array(items) | Value::Slice(items) if items.is_bytes() => Value::List(items),
        Value::Array(items) | Value::Slice(items) => Value::List(Items::of(Items::taken(items))),
        Value::Bytes(..) => Value::List(cells_of(&value)),
        other => other,
    }
}

/// An item of `int[2][3](7)`: the value itself, or a row of it in an array of arrays (2392).
fn filled(item: &Ty, value: &Value) -> Value {
    match item {
        Ty::Array(inner, length) => match (matches!(**inner, Ty::Array(..)), Items::filled(value, *length)) {
            (false, Some(Some(items))) => Value::Array(items),
            _ => Value::Array(Items::of((0..*length).map(|_| cell(filled(inner, value))).collect())),
        },
        _ => fresh(value),
    }
}

/// The value every item of `byte[16]` starts with; a row of zeros in an array of arrays.
fn zero(ty: &Ty) -> Value {
    match ty {
        Ty::Array(item, length) => match (matches!(**item, Ty::Array(..)), Items::filled(&zero(item), *length)) {
            (false, Some(Some(items))) => Value::Array(items),
            _ => Value::Array(Items::of((0..*length).map(|_| cell(zero(item))).collect())),
        },
        Ty::Int(ty) => Value::Int(*ty, 0),
        Ty::Float(ty) => Value::Float(*ty, 0.0),
        Ty::Bool => Value::Bool(false),
        Ty::Nullable(_) => Value::Null,
        _ => unreachable!("the checker only lets a type with a zero value be filled this way"),
    }
}

/// A `string`, also behind borrows and pointers: `p.write(x)` with `string* p`.
fn is_text_behind(mut ty: &Ty) -> bool {
    while let Ty::Read(inner) | Ty::Ref(inner) | Ty::Ptr(inner) = ty {
        ty = inner;
    }
    *ty == Ty::Str
}

/// The cell a `ref` or `read` variable stands for.
fn behind_borrows(mut target: Cell) -> Cell {
    loop {
        let inner = match &*target.borrow() {
            Value::Borrow(inner) => inner.clone(),
            _ => break,
        };
        target = inner;
    }
    target
}

impl Value {
    /// How a number, a `bool` or text is written. Structs and enums go through `Interp::show`.
    fn format(&self) -> String {
        match self {
            Value::Int(_, value) => value.to_string(),
            Value::Float(ty, value) => show_float(*value, *ty),
            Value::Bool(value) => value.to_string(),
            Value::Char(value) => value.to_string(),
            Value::Str(text) | Value::Fmt(text) => text.to_string(),
            _ => unreachable!("the checker only lets printable values through"),
        }
    }

    /// How the value is written in an `assert` message: strings are quoted.
    fn debug(&self) -> String {
        match self {
            Value::Str(text) | Value::Fmt(text) => crate::plain::quoted(text),
            Value::Char(value) => quoted_char(*value),
            Value::Null => "null".to_string(),
            Value::Int(..) | Value::Float(..) | Value::Bool(_) => self.format(),
            _ => "(value)".to_string(),
        }
    }
}

/// Why the program stopped.
#[derive(Debug)]
pub enum Stop {
    Diag(Diag),
    /// What a check found wrong in the program, which was not started (choice 2477).
    Errors(crate::diag::Diags),
    /// Output was closed (`program | head`): exit silently.
    OutputClosed,
    /// Writing to output failed: stop with a message.
    OutputFailed(String),
    /// `main` returned an error: the text of the error.
    Failed(String),
    /// The test command ran and at least one test failed; the report is already written.
    TestsFailed,
    /// `exit(code)`: the program ends with this code.
    Exit(u8),
    /// A task under a `TaskGroup` panicked, which was told where it did: the program ends with 1
    /// (choice 2634), or the task that waited for it panicked in turn and ended the run.
    Panicked,
}

/// What a program sees around it besides its output: the words of its command line, its
/// input and the standard error.
pub struct World<'w> {
    /// The words after the program's name, as the system gave them: they are checked to be
    /// UTF-8 when `main` takes them.
    pub args: Vec<Vec<u8>>,
    pub input: Box<dyn Read + Send + 'static>,
    /// The input is a terminal: what was printed goes out before the program waits for a line.
    pub input_is_terminal: bool,
    /// The input can make the program wait (a pipe, a terminal): an async read of it waits on
    /// a thread of its own, and a cancel can end the wait. Input in memory or in a file is
    /// read where it is asked for.
    pub input_waits: bool,
    /// The standard error is a terminal that shows colours: `System.colourTerminal()`, which
    /// `Log` asks (choice 1455). False where `err` is not the standard error.
    pub err_colour: bool,
    /// The output and the standard error are terminals: `Stdout.isTerminal()` and
    /// `Stderr.isTerminal()` (choice 1901). False where the output or `err` is not the
    /// program's own.
    pub output_is_terminal: bool,
    pub err_is_terminal: bool,
    pub err: &'w mut (dyn Write + Send + 'static),
}

impl From<Diag> for Stop {
    fn from(diag: Diag) -> Stop {
        Stop::Diag(diag)
    }
}

impl From<crate::diag::Diags> for Stop {
    fn from(found: crate::diag::Diags) -> Stop {
        Stop::Errors(found)
    }
}

/// Why evaluation is being abandoned. Besides a stop of the whole program, an arm of a
/// `match` can leave from inside an expression with `return`, `break` or `continue`; these
/// travel up to the call or the loop they belong to.
enum Unwind {
    /// Boxed, so that every `Res` the interpreter passes back is small: a deep recursion of the
    /// program holds one in each frame of the walk (choice 1823).
    Stop(Box<Stop>),
    Return(Value),
    /// A `break` or a `continue` in an arm of a `match` inside an expression, with the loop
    /// it names, if it names one.
    Break(Option<String>),
    Continue(Option<String>),
    /// Another fiber stopped the run, and this one ends without a word.
    Abandon,
}

impl From<Diag> for Unwind {
    fn from(diag: Diag) -> Unwind {
        // A panic under a group ends the task alone: it is told before anything else runs, and
        // what the frames hold is let go as they unwind, as compiled code has it (2628).
        if diag.kind == crate::diag::Kind::Panic && isolates_now() {
            UNWINDING.with(|unwinding| unwinding.set(true));
            UNTOLD.with(|untold| *untold.borrow_mut() = Some(diag.clone()));
            return Unwind::Stop(Box::new(Stop::Diag(diag)));
        }
        ending();
        Unwind::Stop(Box::new(Stop::Diag(diag)))
    }
}

/// The panic of a task that panicked under a group, where it is waited for: told already.
fn repanic() -> Unwind {
    match isolates_now() {
        true => UNWINDING.with(|unwinding| unwinding.set(true)),
        false => ending(),
    }
    Unwind::Stop(Box::new(Stop::Panicked))
}

impl From<Stop> for Unwind {
    fn from(stop: Stop) -> Unwind {
        Unwind::Stop(Box::new(stop))
    }
}

type Res<T> = Result<T, Unwind>;

/// A thread for a piece of work beside the fibers of the run. A system that gives no more
/// threads makes it a panic of the program, at `at`, as a task the system refuses a thread
/// for is.
fn beside<T: Send + 'static>(at: Span, what: &str, work: impl FnOnce() -> T + Send + 'static) -> Res<std::thread::JoinHandle<T>> {
    std::thread::Builder::new().spawn(work).map_err(|error| Diag::panic(at, format!("the system refused a thread for {what}: {error}")).into())
}

enum Flow {
    Next,
    /// `break` and `continue`, with the loop they name, if they name one.
    Break(Option<String>),
    Continue(Option<String>),
    Return(Value),
}

/// What a loop does after a round of its body.
enum Round {
    Next,
    Stop,
    /// A `return`, or a `break` or `continue` that names a loop around this one.
    Leave(Flow),
}

fn round(flow: Flow, label: Option<&Label>) -> Round {
    let ours = |named: &Option<String>| named.as_ref().is_none_or(|name| label.is_some_and(|label| label.name == *name));
    match flow {
        Flow::Next => Round::Next,
        Flow::Continue(named) if ours(&named) => Round::Next,
        Flow::Break(named) if ours(&named) => Round::Stop,
        flow => Round::Leave(flow),
    }
}

/// Moves the names of an `is` that the checker lets the code after an `if` or `while` see
/// out of the scope of its condition, into the scope around the statement.
fn keep_names(after: &[String], mut names: Scope, frame: &mut Frame) {
    for name in after {
        if let Some(value) = names.remove(name) {
            frame.scopes.last_mut().expect("an open scope").insert(name.clone(), value);
        }
    }
}

/// What a loop body did, when it left from inside an expression: a `break` or `continue`
/// in a `match` arm ends here.
fn loop_flow(result: Res<Flow>) -> Res<Flow> {
    match result {
        Err(Unwind::Break(label)) => Ok(Flow::Break(label)),
        Err(Unwind::Continue(label)) => Ok(Flow::Continue(label)),
        other => other,
    }
}

/// The variant and the cells of an enum value, behind pointers and borrows.
fn enum_parts(mut value: Value) -> (usize, Rc<Vec<Cell>>) {
    loop {
        value = match value {
            Value::Enum(_, index, fields) => return (index, fields),
            Value::Ptr(inner) | Value::Borrow(inner) => inner.borrow().clone(),
            Value::Shared(held) => held.value.borrow().clone(),
            _ => unreachable!("the checker only lets enums be matched"),
        };
    }
}

/// Whether the value in `held` matches the pattern, and what the names in it take: what the
/// value holds there, or with `borrowed` a borrow of it. Through a borrow the names borrow.
fn fits(pattern: &Pattern, held: &Cell, borrowed: bool, binds: &mut Vec<(String, Value)>) -> bool {
    // A pattern other than a name, `_` or `null` takes only a value that is not `null`.
    let null = matches!(owned(held.borrow().clone()), Value::Null);
    match &pattern.kind {
        PatternKind::Wildcard => true,
        PatternKind::Null => null,
        PatternKind::Or(alternatives) => {
            let before = binds.len();
            alternatives.iter().any(|alternative| {
                binds.truncate(before);
                fits(alternative, held, borrowed, binds)
            })
        }
        _ if null && !matches!(pattern.kind, PatternKind::Bind(_)) => false,
        PatternKind::Bool(wanted) => matches!(strip(held.borrow().clone()), Value::Bool(found) if found == *wanted),
        PatternKind::Range(low, high) => {
            let (PatternKind::Int(low), PatternKind::Int(high)) = (&low.kind, &high.kind) else {
                unreachable!("the checker turns the ends of a range into numbers")
            };
            let found = match strip(held.borrow().clone()) {
                Value::Int(_, number) => number,
                Value::Char(value) => value as i128,
                _ => unreachable!("the checker lets a range match only a number or a character"),
            };
            (*low..=*high).contains(&found)
        }
        PatternKind::Bind(name) => {
            let bound = if borrowed { Value::Borrow(held.clone()) } else { held.borrow().clone() };
            binds.push((name.clone(), bound));
            true
        }
        PatternKind::Int(wanted) => match strip(held.borrow().clone()) {
            Value::Int(_, number) => number == *wanted,
            Value::Char(value) => value as i128 == *wanted,
            _ => unreachable!("the checker lets a number match only a number or a character"),
        },
        PatternKind::Char(_) => unreachable!("the checker turns a character into a number"),
        PatternKind::Str(text) => match strip(held.borrow().clone()) {
            Value::Str(found) => *found == *text,
            _ => unreachable!("the checker lets a text match only a text"),
        },
        PatternKind::Variant { index, args, .. } => {
            let value = held.borrow().clone();
            let borrowed = borrowed || matches!(value, Value::Borrow(_));
            let (found, fields) = enum_parts(value);
            found == *index && args.iter().flatten().zip(fields.iter()).all(|(arg, field)| fits(arg, field, borrowed, binds))
        }
        PatternKind::Tuple(patterns) => {
            let value = held.borrow().clone();
            let borrowed = borrowed || matches!(value, Value::Borrow(_));
            let items = tuple_items(value);
            patterns.iter().zip(items.iter()).all(|(pattern, item)| fits(pattern, item, borrowed, binds))
        }
    }
}

/// The items of a tuple value, behind pointers and borrows.
fn tuple_items(mut value: Value) -> Rc<Fields> {
    loop {
        value = match value {
            Value::Struct(_, fields) => return fields,
            Value::Ptr(inner) | Value::Borrow(inner) => inner.borrow().clone(),
            Value::Shared(held) => held.value.borrow().clone(),
            _ => unreachable!("the checker only lets a tuple pattern match a tuple"),
        };
    }
}

/// Variables of one function call.
struct Frame {
    scopes: Vec<Scope>,
    /// The items each borrow held apart from another took (choices 2011-2015), by where it is
    /// written: the first and the end.
    windows: Vec<((usize, usize), (i128, i128))>,
    /// The values with no name that the statement running made and lent (a receiver, a
    /// `read make()`, the struct a field is read from), in the order they were made. They
    /// end with the statement, newest first, as in compiled code (choices 2348, 2351);
    /// sooner after the test of an `if` or a `while`, the collection of a `for`, and a part
    /// that runs only sometimes (2349).
    temps: Vec<Cell>,
}

/// The names of one block, in the order they were declared. They end in the reverse order
/// (`dispose` order): what is declared later may have borrowed from what is declared earlier.
#[derive(Default)]
struct Scope(Vec<(String, Cell)>);

impl Scope {
    fn get(&self, name: &str) -> Option<&Cell> {
        self.0.iter().rev().find(|(each, _)| each == name).map(|(_, slot)| slot)
    }

    fn insert(&mut self, name: String, slot: Cell) {
        match self.0.iter_mut().find(|(each, _)| *each == name) {
            Some(found) => found.1 = slot,
            None => self.0.push((name, slot)),
        }
    }

    fn remove(&mut self, name: &str) -> Option<Cell> {
        let at = self.0.iter().position(|(each, _)| each == name)?;
        Some(self.0.remove(at).1)
    }

    /// The newest name, taken out to end.
    fn pop(&mut self) -> Option<Cell> {
        self.0.pop().map(|(_, slot)| slot)
    }

    /// The name of a round of a loop, given the value of this round: in the cell of the round
    /// before, which `end_round` left empty, or in one of its own the first time.
    fn start_round(&mut self, name: &str, value: Value) {
        match self.0.last() {
            Some((_, slot)) => *slot.borrow_mut() = value,
            None => self.0.push((name.to_string(), cell(value))),
        }
    }

    /// The value of the name of a round ends where the scope of the round would end, by
    /// `let_go`. Its cell is kept for the next round when no one else holds it (no borrow
    /// outlives the round), so that a round does not make a name and a cell anew and give
    /// back their memory.
    fn end_round(&mut self) {
        let Some((_, slot)) = self.0.last() else { return };
        if Rc::strong_count(slot) == 1 && Rc::weak_count(slot) == 0 {
            let value = slot.replace(Value::Null);
            let_go(value);
        } else if let Some(slot) = self.pop() {
            let_go_cell(slot);
        }
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        while let Some((_, slot)) = self.0.pop() {
            let_go_cell(slot);
        }
    }
}

/// The place that holds what a `match` looks at: let go by `let_go` when the `match` ends,
/// however it ends (an arm may return or break), so that a value nested deep that an arm took
/// is not let go by the recursion of Rust's drop (choice 2686).
struct Subject(Option<Cell>);

impl Drop for Subject {
    fn drop(&mut self) {
        if let Some(held) = self.0.take() {
            let_go_cell(held);
        }
    }
}

/// Lets a place go: its value, if this was the last place that held it, by `let_go`.
fn let_go_cell(slot: Cell) {
    if let Ok(only) = Rc::try_unwrap(slot) {
        let_go(only.into_inner());
    }
}

/// Lets a value go with a list of its own on the heap, not by the recursion of Rust's drop,
/// so that a value nested as deep as memory holds (a chain of ten million links) is let go
/// without running out of stack (choice 1820): the parts only it holds are taken apart, and
/// each is let go in the order the recursion would (the first field first, each with all it
/// holds), so a `Writer` inside writes its buffer where it did. A part another place holds
/// too, an `IDisposable` struct (its fields wait for `dispose`) and what holds nothing are let
/// go as they are.
fn let_go(value: Value) {
    if !takes_apart(&value) {
        return;
    }
    // The list is kept for the next value this thread lets go; a value let go inside this one
    // (a task's frame) finds it taken and makes its own.
    let mut left = LET_GO.take();
    left.push(value);
    while let Some(value) = left.pop() {
        // What it held goes on the list first field last, so that the first is let go next.
        match value {
            Value::Ptr(cell) => {
                if let Ok(only) = Rc::try_unwrap(cell) {
                    left.push(only.into_inner());
                }
            }
            Value::Enum(_, _, fields) => {
                if let Ok(cells) = Rc::try_unwrap(fields) {
                    keep_parts(&mut left, cells);
                }
            }
            Value::List(items) | Value::Array(items) | Value::Slice(items) => {
                if let Ok(items) = Rc::try_unwrap(items) {
                    keep_parts(&mut left, items.held());
                }
            }
            Value::Struct(_, fields) => {
                if let Ok(mut fields) = Rc::try_unwrap(fields) {
                    if fields.disposed_as.is_none() {
                        keep_parts(&mut left, std::mem::take(&mut fields.cells));
                    }
                }
            }
            Value::Map(entries) => {
                if let Ok(entries) = Rc::try_unwrap(entries) {
                    for (key, item) in entries.into_inner().held.into_iter().rev() {
                        if let Ok(only) = Rc::try_unwrap(item) {
                            left.push(only.into_inner());
                        }
                        left.push(key);
                    }
                }
            }
            Value::Set(items) => {
                if let Ok(items) = Rc::try_unwrap(items) {
                    left.extend(items.into_inner().held.into_iter().rev());
                }
            }
            Value::Shared(held) => {
                if Rc::strong_count(&held) == 1 {
                    // `Held` leaves `LIVE` as it is let go; its value is then this cell's alone.
                    let value = held.value.clone();
                    drop(held);
                    if let Ok(only) = Rc::try_unwrap(value) {
                        left.push(only.into_inner());
                    }
                }
            }
            other => drop(other),
        }
    }
    // A list grown by a deep value is not kept.
    if left.capacity() <= 4096 {
        LET_GO.set(left);
    }
}

thread_local! {
    /// The list `let_go` works with, kept between values.
    static LET_GO: std::cell::Cell<Vec<Value>> = const { std::cell::Cell::new(Vec::new()) };
}

/// Puts the parts only this value held on the list, the first last. A part that is a number,
/// a truth, a character or a text is let go here: nothing happens when it goes, so the order
/// does not show, and a list of sixteen million bytes does not put as many values on the list
/// (46 bytes each) to let them go.
fn keep_parts(left: &mut Vec<Value>, parts: Vec<Cell>) {
    for part in parts.into_iter().rev() {
        if let Ok(only) = Rc::try_unwrap(part) {
            let value = only.into_inner();
            if !goes_unseen(&value) {
                left.push(value);
            }
        }
    }
}

/// Whether nothing happens when a value is let go but that its memory is given back: it holds
/// no other value, and nothing is written, closed or counted where it ends.
fn goes_unseen(value: &Value) -> bool {
    matches!(value, Value::Int(..) | Value::Float(..) | Value::Bool(_) | Value::Char(_) | Value::Str(_) | Value::Fmt(_) | Value::Void | Value::Null)
}

/// Whether a value holds others that `let_go` takes apart.
fn takes_apart(value: &Value) -> bool {
    matches!(value, Value::Ptr(_) | Value::Enum(..) | Value::Array(_) | Value::Slice(_) | Value::List(_) | Value::Struct(..) | Value::Shared(_) | Value::Map(_) | Value::Set(_))
}

impl Frame {
    fn slot(&self, name: &str) -> Cell {
        match self.scopes.iter().rev().find_map(|scope| scope.get(name)) {
            Some(slot) => slot.clone(),
            None => stream_slot(name).expect("names are checked before running"),
        }
    }

    fn declare(&mut self, name: &str, value: Value) {
        self.scopes.last_mut().expect("an open scope").insert(name.to_string(), cell(value));
    }
}

/// What the fibers of a run share. The input is taken out of the world into a block of its own.
fn shared<'a>(out: &'a mut dyn Write, mut world: World<'a>, ffi: crate::ffi::Library, sources: &'a crate::source::Sources) -> Shared<'a> {
    let source = std::mem::replace(&mut world.input, Box::new(std::io::empty()));
    let input = crate::input::Input::new(source, world.input_waits);
    Shared { out: RefCell::new(out), world: RefCell::new(world), input: RefCell::new(input), test_err: RefCell::new(String::new()), sched: Sched::new(), ffi, children: RefCell::new(HashMap::new()), sources, handles: RefCell::new(HashMap::new()) }
}

pub fn run_program<'a>(prog: &'a Program, sources: &'a crate::source::Sources, out: &'a mut dyn Write, world: World<'a>) -> Result<(), Stop> {
    let src = sources.text.as_str();
    let funcs = prog.funcs.iter().map(|func| (func.name.as_str(), func)).collect();
    let mut methods: HashMap<&str, HashMap<&str, &Func>> = HashMap::new();
    for decl in &prog.structs {
        methods.insert(&decl.name, decl.methods.iter().map(|method| (method.name.as_str(), method)).collect());
    }
    for decl in &prog.enums {
        methods.insert(&decl.name, decl.methods.iter().map(|method| (method.name.as_str(), method)).collect());
    }
    let structs = prog.structs.iter().map(|decl| (decl.name.as_str(), decl)).collect();
    let enums = prog.enums.iter().map(|decl| (decl.name.as_str(), decl)).collect();
    let aliases = prog.aliases.iter().map(|alias| (alias.name.as_str(), &alias.ty)).collect();
    let ffi = crate::ffi::Library::open(prog, false).map_err(Stop::Diag)?;
    let io = shared(out, world, ffi, sources);
    let consts = Consts::given(prog);
    let windows = Windows::of(prog);
    let libraries = libraries(prog);
    std::thread::scope(|scope| {
        let mut interp = Interp { funcs, methods, structs, enums, src, io: &io, scope, me: 0, in_test: false, guards: Vec::new(), aliases, started: Vec::new(), plain: &prog.plain, hints: &prog.hints, foreign: &prog.foreign, libraries: &libraries, errno: [0; 2], locking: 0, atomics: 0, consts: &consts, windows: &windows, capture: std::ptr::null(), captured: None, grouping: None, yields: Vec::new(), iter_call: None, iter_run: false };
        // A fault of the interpreter itself still ends the tasks that wait, so that the scope
        // does not wait for their threads forever; then it goes on as the fault it is.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_main(&mut interp)));
        interp.end_fibers();
        // A terminal made raw and not put back is put back as it was (2050).
        crate::sys::terminal_back();
        result.unwrap_or_else(|crash| std::panic::resume_unwind(crash))
    })
}

fn run_main(interp: &mut Interp) -> Result<(), Stop> {
    let first = LIVE.with(|live| live.borrow().next);
    open_streams();
    let main = interp.funcs["main"];
    // `main(List<string> args)`: the words of the command line, each a name of the system made
    // text (choice 1950).
    let mut args = Vec::new();
    if !main.params.is_empty() {
        let mut words = Vec::new();
        let given = std::mem::take(&mut interp.io.world.borrow_mut().args);
        for word in given {
            words.push(cell(Value::Str(Rc::new(crate::names::text_of(&word)))));
        }
        args.push(Value::List(Items::of(words)));
    }
    let result = match interp.call(main, None, args, main.name_span) {
        // `Result<void, E> main()` ended with `Error(cause)`: the cause is written out.
        Ok(Value::Enum(_, 1, fields)) => {
            let cause = fields[0].borrow().clone();
            interp.show(&cause, false, main.name_span).and_then(|text| Err(Unwind::Stop(Box::new(Stop::Failed(text)))))
        }
        other => other,
    };
    // What the statics hold is let go: it is not a leak.
    interp.consts.drop_statics();
    match result {
        // What `main` owned is gone; a `shared` value still alive holds itself up.
        Ok(_) => match interp.leaked(first, "the program") {
            Some(report) => Err(Stop::Diag(report)),
            // A task under a group panicked: told where it did, and the program ends with 1 (2634).
            None if interp.io.sched.lock().panicked => Err(Stop::Panicked),
            None => Ok(()),
        },
        Err(Unwind::Stop(stop)) => Err(*stop),
        Err(_) => unreachable!("`return` ends at its call, `break` and `continue` at their loop; fiber 0 is not abandoned"),
    }
}

/// Runs every `test` block and writes one line for each: `ok` or `FAIL` with the reason.
/// Gives how many passed and how many failed. A test that fails does not stop the others.
pub fn run_tests<'a>(prog: &'a Program, sources: &'a crate::source::Sources, out: &'a mut dyn Write, world: World<'a>) -> Result<(usize, usize), Stop> {
    let src = sources.text.as_str();
    let funcs = prog.funcs.iter().map(|func| (func.name.as_str(), func)).collect();
    let mut methods: HashMap<&str, HashMap<&str, &Func>> = HashMap::new();
    for decl in &prog.structs {
        methods.insert(&decl.name, decl.methods.iter().map(|method| (method.name.as_str(), method)).collect());
    }
    for decl in &prog.enums {
        methods.insert(&decl.name, decl.methods.iter().map(|method| (method.name.as_str(), method)).collect());
    }
    let structs = prog.structs.iter().map(|decl| (decl.name.as_str(), decl)).collect();
    let enums = prog.enums.iter().map(|decl| (decl.name.as_str(), decl)).collect();
    let aliases = prog.aliases.iter().map(|alias| (alias.name.as_str(), &alias.ty)).collect();
    let ffi = crate::ffi::Library::open(prog, true).map_err(Stop::Diag)?;
    let io = shared(out, world, ffi, sources);
    let consts = Consts::given(prog);
    let windows = Windows::of(prog);
    let libraries = libraries(prog);
    std::thread::scope(|scope| {
        let mut interp = Interp { funcs, methods, structs, enums, src, io: &io, scope, me: 0, in_test: true, guards: Vec::new(), aliases, started: Vec::new(), plain: &prog.plain, hints: &prog.hints, foreign: &prog.foreign, libraries: &libraries, errno: [0; 2], locking: 0, atomics: 0, consts: &consts, windows: &windows, capture: std::ptr::null(), captured: None, grouping: None, yields: Vec::new(), iter_call: None, iter_run: false };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_each_test(&mut interp, prog, sources)));
        interp.end_fibers();
        result.unwrap_or_else(|crash| std::panic::resume_unwind(crash))
    })
}

fn run_each_test<'a>(interp: &mut Interp<'a, '_>, prog: &'a Program, sources: &crate::source::Sources) -> Result<(usize, usize), Stop> {
    let (mut passed, mut failed) = (0, 0);
    for test in &prog.tests {
        // Nothing is shared between tests: each starts with variables of its own, and with
        // statics not used yet, as each compiled test runs in a process of its own.
        interp.consts.drop_statics();
        interp.io.test_err.borrow_mut().clear();
        interp.io.sched.lock().panicked = false;
        open_streams();
        let first = LIVE.with(|live| live.borrow().next);
        let mut frame = Frame { scopes: vec![Scope::default()], windows: Vec::new(), temps: Vec::new() };
        let ended = match interp.block(&test.body, &mut frame) {
            Ok(Flow::Return(value)) | Err(Unwind::Return(value)) => Ok(value),
            Ok(_) => Ok(Value::Void),
            Err(other) => Err(other),
        };
        drop(frame);
        interp.guards.clear();
        // A test that ended with an error leaves the tasks it did not wait for: they run now.
        // One that stopped leaves the fibers that still wait: they end.
        let ended = match ended {
            Err(Unwind::Stop(stop)) => {
                interp.started.clear();
                interp.end_fibers();
                Err(Unwind::Stop(stop))
            }
            ended => match interp.unwaited() {
                Ok(()) => ended,
                Err(stop) => {
                    interp.started.clear();
                    interp.end_fibers();
                    Err(stop)
                }
            },
        };
        // A test that passes and leaves `shared` values alive fails with the report; what the
        // statics hold is not one.
        interp.consts.drop_statics();
        let ended = match ended {
            Ok(Value::Enum(name, 1, fields)) => Ok(Value::Enum(name, 1, fields)),
            Ok(value) => match interp.leaked(first, "the test") {
                Some(report) => Err(Unwind::Stop(Box::new(Stop::Diag(report)))),
                None => Ok(value),
            },
            other => other,
        };
        let reason = match ended {
            // `try` met an error: the test fails with it.
            Ok(Value::Enum(_, 1, fields)) => {
                let cause = fields[0].borrow().clone();
                match interp.show(&cause, false, test.name_span) {
                    Ok(text) => Some(crate::failed_line(&text)),
                    Err(Unwind::Stop(stop)) => return Err(*stop),
                    Err(_) => unreachable!("writing a value does not leave a loop or a function"),
                }
            }
            // A task of a group panicked: told where it did, and the test fails (2627).
            Ok(_) if interp.io.sched.lock().panicked => Some(String::new()),
            Ok(_) => None,
            Err(Unwind::Stop(stop)) => match *stop {
                Stop::Diag(diag) => Some(diag.render_in(sources)),
                Stop::Panicked => Some(String::new()),
                stop => return Err(stop),
            },
            Err(_) => unreachable!("`break` and `continue` end at their loop"),
        };
        let reason = reason.map(|reason| format!("{}{reason}", interp.io.test_err.borrow()));
        // A test of a module is written with its module in front: `stock: nothing ships ...`.
        let name = match sources.file_at(test.name_span.start).module.as_str() {
            "" => test.name.clone(),
            module => format!("{module}: {}", test.name),
        };
        let line = match &reason {
            None => {
                passed += 1;
                format!("ok    {name}")
            }
            Some(reason) => {
                failed += 1;
                format!("FAIL  {name}\n{}", reason.trim_end())
            }
        };
        match interp.write_line(&line) {
            Ok(()) => {}
            Err(Unwind::Stop(stop)) => return Err(*stop),
            Err(_) => unreachable!("writing a line does not leave a loop or a function"),
        }
    }
    let summary = match failed {
        0 => format!("{passed} test(s) passed"),
        _ => format!("{failed} of {} test(s) failed", passed + failed),
    };
    match interp.write_line(&summary) {
        Ok(()) => Ok((passed, failed)),
        Err(Unwind::Stop(stop)) => Err(*stop),
        Err(_) => unreachable!("writing a line does not leave a loop or a function"),
    }
}

/// `n` of an index written `^n`, read as `End - n` (1921).
fn from_end(expr: &Expr) -> Option<&Expr> {
    match &expr.kind {
        ExprKind::Binary(BinOp::Sub, end, count) if matches!(end.kind, ExprKind::End) => Some(count),
        _ => None,
    }
}

/// The panic of a count from the end outside `length` (an end of a range: `bound`), with what
/// may be counted, as compiled code says it.
fn from_end_panic(span: Span, count: i128, length: i128, bound: bool) -> Diag {
    let (what, hint) = match (bound, length) {
        (true, _) => ("range bound", format!("an end of a range goes from `^0`, the end, to `^{length}`, the start")),
        (false, 0) => ("index", "it is empty, so there is nothing to count from the end".to_string()),
        (false, 1) => ("index", "from the end, `^1` is the only one".to_string()),
        (false, _) => ("index", format!("from the end, `^1` is the last and `^{length}` the first")),
    };
    Diag::panic(span, format!("{what} ^{count} is out of range: the length is {length}")).hint(hint)
}

/// The length `^n` counts back from: of a text in bytes, of a list, an array or a slice in items.
fn length_of(holder: &Value) -> i128 {
    match holder {
        Value::Str(text) => text.len() as i128,
        Value::List(items) | Value::Array(items) | Value::Slice(items) => items.len() as i128,
        Value::Bytes(_, start, end) => (end - start) as i128,
        other => cells_of(other).len() as i128,
    }
}

struct Interp<'a, 'e> {
    funcs: HashMap<&'a str, &'a Func>,
    /// Functions written in struct bodies: struct name, then function name.
    methods: HashMap<&'a str, HashMap<&'a str, &'a Func>>,
    structs: HashMap<&'a str, &'a StructDecl>,
    enums: HashMap<&'a str, &'a EnumDecl>,
    src: &'a str,
    /// The output, the world, and what the running test wrote with `printError` (shown under
    /// the test's `FAIL` line, and dropped when the test passes, as compiled tests do).
    io: &'a Shared<'e>,
    /// Where the threads of fibers are started.
    scope: &'a std::thread::Scope<'a, 'e>,
    /// The fiber this runs on.
    me: usize,
    /// Running the test command: `exit` fails the test instead of ending the program.
    in_test: bool,
    /// The borrows of `shared checked` values in progress, the latest last. Each part of the
    /// program that lends one drops what it added when it ends.
    guards: Vec<Guard>,
    aliases: HashMap<&'a str, &'a TypeExpr>,
    /// The tasks this fiber started that it has not waited for yet.
    started: Vec<Rc<RefCell<Task>>>,
    /// The types of the fields of each struct of plain data: how it lies in raw memory.
    plain: &'a crate::raw::PlainTypes,
    /// What each function of C takes and gives (see `Program::foreign`).
    foreign: &'a HashMap<String, (Vec<Ty>, Ty)>,
    /// Where the files of the language's own module and of the packages are in the text: a panic
    /// in them is shown at the call of the program's own code that led there (see `call`).
    libraries: &'a [(usize, usize)],
    /// The `errno` of this fiber and, on Windows, its last error of the system
    /// (`GetLastError`): what the last call of C left, and what the next one starts with
    /// (`C.errno()`, `C.setErrno(n)`, `C.lastError()`, `C.setLastError(n)`). Kept here, since
    /// the interpreter's own work between two calls of C may change the system's.
    errno: [i32; 2],
    /// How many `lock` blocks this fiber is inside: an atomic operation there does not give the
    /// turn away, since no other task may take a lock this one holds.
    locking: usize,
    /// The task given to a group as it is started (`group.add(f(x))`): its place (choice 2632).
    grouping: Option<Span>,
    /// How many atomic operations this fiber has done: the turn goes to another every
    /// `ATOMICS_PER_TURN` of them.
    atomics: u64,
    /// The values of the consts.
    consts: &'a Consts<'a>,
    /// The borrows held apart from others (see `Program::windows`).
    windows: &'a Windows<'a>,
    /// The hint of a panic at a place, where the checker wrote one (see `Program::hints`).
    hints: &'a std::collections::BTreeMap<(usize, usize), String>,
    /// The index or the range whose items the borrow being taken takes, and those items once it
    /// is reached.
    capture: *const Expr,
    captured: Option<(i128, i128)>,
    /// The loops that go over an iterator function now running, the innermost last: a `yield`
    /// of the function runs a round of the last one.
    yields: Vec<Over<'a>>,
    /// The call at the head of a `for` over an iterator function, with what it was given: kept
    /// by `call` for the loop, which runs it once the loop is ready for its items.
    iter_call: Option<(&'a Func, Option<Value>, Vec<Value>, Span)>,
    /// The call `call` is given now is that one, to be run.
    iter_run: bool,
}

/// A `for` over an iterator function, while the function runs: the frame of the function the
/// loop is written in, which a round of the body runs in, and the body.
struct Over<'a> {
    frame: Frame,
    var: &'a str,
    body: &'a Block,
    /// The scope of `frame` that holds the name of the round.
    depth: usize,
    /// How the body left the loop, once it has: the iterator function ends where it gave the
    /// item, and the loop goes this way.
    left: Option<Res<Flow>>,
}

/// What `Interp::windows` reads: the borrows held apart from others, and every borrow one is
/// held apart from (choices 2011-2015).
struct Windows<'a> {
    checks: &'a BTreeMap<(usize, usize), Vec<WindowCheck>>,
    kept: std::collections::HashSet<(usize, usize)>,
}

impl<'a> Windows<'a> {
    fn of(prog: &'a Program) -> Windows<'a> {
        let kept = prog.windows.iter().flat_map(|(key, checks)| std::iter::once(*key).chain(checks.iter().map(|check| check.other))).collect();
        Windows { checks: &prog.windows, kept }
    }
}

/// The values of the consts, each in a cell of its own, made the first time it is read. When
/// the program runs they come from what the checker found; when the checker finds them, from
/// running each initializer, the consts it names first.
pub struct Consts<'a> {
    inits: HashMap<&'a str, &'a Expr>,
    given: &'a BTreeMap<String, (Ty, ConstVal)>,
    embeds: &'a [Embed],
    cells: RefCell<HashMap<String, Cell>>,
    /// The consts being found, the outer first: one that needs itself is found here.
    finding: RefCell<Vec<String>>,
    /// The statics: the value of each that the checker found, and the function that finds each
    /// of the others.
    static_values: HashMap<&'a str, &'a ConstVal>,
    static_inits: HashMap<&'a str, &'a str>,
    /// Each static that has been used: its value, or the fiber that is finding it.
    statics: RefCell<HashMap<String, StaticState>>,
    /// The static each fiber waits for, while another finds it.
    static_waits: RefCell<HashMap<usize, String>>,
}

/// A static that has been used: found, or being found by a fiber.
#[derive(Clone)]
enum StaticState {
    Found(Cell),
    Finding(usize),
}

impl<'a> Consts<'a> {
    fn given(prog: &'a Program) -> Consts<'a> {
        let static_values = prog.statics.iter().filter_map(|decl| decl.value.as_ref().map(|value| (decl.name.as_str(), value))).collect();
        let static_inits = prog.statics.iter().map(|decl| (decl.name.as_str(), decl.init.as_str())).collect();
        Consts { inits: HashMap::new(), given: &prog.const_values, embeds: &prog.embeds, cells: RefCell::new(HashMap::new()), finding: RefCell::new(Vec::new()), static_values, static_inits, statics: RefCell::new(HashMap::new()), static_waits: RefCell::new(HashMap::new()) }
    }

    /// The statics are let go, as if never used: before each test, and when a program or a
    /// test ends, so that what they hold is not a leak.
    fn drop_statics(&self) {
        let gone = std::mem::take(&mut *self.statics.borrow_mut());
        drop(gone);
    }
}

/// A value of a const as the interpreter holds it.
fn value_of(found: &ConstVal) -> Value {
    match found {
        ConstVal::Int(ty, value) => Value::Int(*ty, *value),
        ConstVal::Float(ty, value) => Value::Float(*ty, *value),
        ConstVal::Bool(value) => Value::Bool(*value),
        ConstVal::Char(value) => Value::Char(*value),
        ConstVal::Str(text) => Value::Str(text.as_str().to_string().into()),
        ConstVal::Array(items) => Value::Array(Items::of_values(items.iter().map(value_of).collect())),
        ConstVal::Bytes(bytes) if keeps_bytes() => Value::Array(Items::of_bytes(Kind::Int(IntTy::Byte), bytes.to_vec())),
        ConstVal::Bytes(bytes) => byte_array(bytes),
        ConstVal::Fill(item, count) => {
            let item = value_of(item);
            match Items::filled(&item, *count) {
                Some(Some(items)) => Value::Array(items),
                // The caller found that there is memory for the items.
                Some(None) => panic!("no memory for an array of {count} items"),
                // One cell for all the items, as for the bytes of `byte_array`.
                None => Value::Array(Items::of(vec![cell(item); *count])),
            }
        }
        ConstVal::Struct(name, fields) => Value::Struct(name.as_str().into(), Fields::plain(fields.iter().map(|field| cell(value_of(field))).collect())),
        ConstVal::Enum(name, index, fields) => Value::Enum(name.as_str().into(), *index, Rc::new(fields.iter().map(|field| cell(value_of(field))).collect())),
    }
}

/// How many items an array of one value has, the items of its rows counted; `None` when they
/// are more than can be counted.
fn filled_items(found: &ConstVal) -> Option<usize> {
    match found {
        ConstVal::Fill(item, count) => count.checked_mul(filled_items(item)?),
        _ => Some(1),
    }
}

/// The array of a const of bytes (`embed`). Nothing writes into the items of a const (a copy
/// gets cells of its own), so each item is one of 256 cells, one for each byte, shared: eight
/// bytes an item instead of a cell of its own, for a file of up to 64 MB (#45).
fn byte_array(bytes: &[u8]) -> Value {
    let cells: Vec<Cell> = (0..=255u8).map(|byte| cell(Value::Int(IntTy::Byte, byte as i128))).collect();
    Value::Array(Items::of(bytes.iter().map(|byte| cells[*byte as usize].clone()).collect()))
}

/// What a const holds, out of the value the interpreter found for it.
fn const_of(found: &Value) -> ConstVal {
    match found {
        Value::Int(ty, value) => ConstVal::Int(*ty, *value),
        Value::Float(ty, value) => ConstVal::Float(*ty, *value),
        Value::Bool(value) => ConstVal::Bool(*value),
        Value::Char(value) => ConstVal::Char(*value),
        Value::Str(text) => ConstVal::Str(text.to_string()),
        Value::Borrow(target) => const_of(&target.borrow()),
        // Bytes are kept as they are, without a value for each first.
        Value::Array(items) if items.is_bytes() => match items.byte_values() {
            Some(bytes) => ConstVal::Bytes(bytes.into()),
            None => ConstVal::Array(items.values().iter().map(const_of).collect()),
        },
        Value::Array(items) if items.cells().iter().all(|item| matches!(*item.borrow(), Value::Int(IntTy::Byte, _))) => ConstVal::Bytes(
            items.cells()
                .iter()
                .map(|item| match *item.borrow() {
                    Value::Int(_, byte) => byte as u8,
                    _ => unreachable!("tested above"),
                })
                .collect(),
        ),
        Value::Array(items) => ConstVal::Array(items.cells().iter().map(|item| const_of(&item.borrow())).collect()),
        Value::Struct(name, fields) => ConstVal::Struct(name.to_string(), fields.iter().map(|field| const_of(&field.borrow())).collect()),
        Value::Enum(name, index, fields) => ConstVal::Enum(name.to_string(), *index, fields.iter().map(|field| const_of(&field.borrow())).collect()),
        _ => unreachable!("the checker gives a const only plain values"),
    }
}

/// Finds the value of each const of the program named in `only`, as the checker has checked its
/// initializer: the interpreter works it out, and a const it names is found first. A panic on
/// the way (an overflow, an index out of range) is a compile error, which tells the const it
/// was found for. A const calls no function (choice 1606): they are all found before the
/// bodies are checked.
pub fn find_consts(prog: &Program, src: &str, only: &std::collections::HashSet<String>) -> Result<BTreeMap<String, ConstVal>, Diag> {
    let none = BTreeMap::new();
    let decls: Vec<&ConstDecl> = prog.consts.iter().filter(|decl| only.contains(&decl.name)).collect();
    run_consts(prog, src, &none, &decls)
}

/// Finds the value of `decl`, made as a const is, once every const is found (`given`): a side
/// of a `const assert`, the value of a static known when the program is compiled.
pub fn find_value(prog: &Program, src: &str, given: &BTreeMap<String, (Ty, ConstVal)>, decl: &ConstDecl) -> Result<ConstVal, Diag> {
    let found = run_consts(prog, src, given, &[decl])?;
    Ok(found.into_values().next().expect("the one value asked for"))
}

/// Finds the value of each of `decls`, as `find_value` does one, the interpreter made ready for
/// them once: the values of many statics, by their names.
pub fn find_values(prog: &Program, src: &str, given: &BTreeMap<String, (Ty, ConstVal)>, decls: &[&ConstDecl]) -> Result<BTreeMap<String, ConstVal>, Diag> {
    run_consts(prog, src, given, decls)
}

fn run_consts(prog: &Program, src: &str, given: &BTreeMap<String, (Ty, ConstVal)>, decls: &[&ConstDecl]) -> Result<BTreeMap<String, ConstVal>, Diag> {
    // Finding a const tells nothing itself (a panic is a mistake given back), so the sources
    // are none: not a copy of the program, lexed again for each static (C7-F3).
    let sources = crate::source::Sources::single("", "");
    let mut sink = std::io::sink();
    let mut err = std::io::sink();
    let world = World { args: Vec::new(), input: Box::new(std::io::empty()), input_is_terminal: false, input_waits: false, err_colour: false, output_is_terminal: false, err_is_terminal: false, err: &mut err };
    let io = shared(&mut sink, world, crate::ffi::Library::default(), &sources);
    let mut consts = Consts { inits: HashMap::new(), given, embeds: &prog.embeds, cells: RefCell::new(HashMap::new()), finding: RefCell::new(Vec::new()), static_values: HashMap::new(), static_inits: HashMap::new(), statics: RefCell::new(HashMap::new()), static_waits: RefCell::new(HashMap::new()) };
    consts.inits = decls.iter().map(|decl| (decl.name.as_str(), &decl.init)).collect();
    let funcs = prog.funcs.iter().map(|func| (func.name.as_str(), func)).collect();
    let mut methods: HashMap<&str, HashMap<&str, &Func>> = HashMap::new();
    for decl in &prog.structs {
        methods.insert(&decl.name, decl.methods.iter().map(|method| (method.name.as_str(), method)).collect());
    }
    for decl in &prog.enums {
        methods.insert(&decl.name, decl.methods.iter().map(|method| (method.name.as_str(), method)).collect());
    }
    let structs = prog.structs.iter().map(|decl| (decl.name.as_str(), decl)).collect();
    let enums = prog.enums.iter().map(|decl| (decl.name.as_str(), decl)).collect();
    let aliases = prog.aliases.iter().map(|alias| (alias.name.as_str(), &alias.ty)).collect();
    let windows = Windows::of(prog);
    let libraries = libraries(prog);
    std::thread::scope(|scope| {
        let mut interp = Interp { funcs, methods, structs, enums, src, io: &io, scope, me: 0, in_test: false, guards: Vec::new(), aliases, started: Vec::new(), plain: &prog.plain, hints: &prog.hints, foreign: &prog.foreign, libraries: &libraries, errno: [0; 2], locking: 0, atomics: 0, consts: &consts, windows: &windows, capture: std::ptr::null(), captured: None, grouping: None, yields: Vec::new(), iter_call: None, iter_run: false };
        let mut found = BTreeMap::new();
        for decl in decls {
            let name = decl.local.clone().unwrap_or_else(|| short_name(&decl.name).to_string());
            // The bytes of `embed` are the value as they are, read once (#45).
            if let ExprKind::Embed(index) = &decl.init.kind {
                if let Some(bytes) = &prog.embeds[*index].bytes {
                    found.insert(decl.name.clone(), ConstVal::Bytes(bytes.clone()));
                    continue;
                }
            }
            // An array of one value is that value and how many (2655); anything else is found
            // as the program would find it.
            let made = match interp.fill_const(&decl.init) {
                Ok(Some(filled)) => Ok(filled),
                Ok(None) => interp.const_cell(&decl.name, decl.name_span).map(|slot| const_of(&slot.borrow())),
                Err(stop) => Err(stop),
            };
            match made {
                Ok(value) => {
                    found.insert(decl.name.clone(), value);
                }
                Err(Unwind::Stop(stop)) if matches!(*stop, Stop::Diag(_)) => {
                    let Stop::Diag(mut diag) = *stop else { unreachable!() };
                    ENDING.with(|ending| ending.set(false));
                    if diag.kind == crate::diag::Kind::Panic {
                        diag.kind = crate::diag::Kind::Error;
                        diag.msg = format!("the value of `{name}` is found when the program is compiled, and this stops it: {}", diag.msg);
                    }
                    return Err(diag);
                }
                Err(_) => unreachable!("a const is a value: nothing in it returns, breaks or waits"),
            }
        }
        Ok(found)
    })
}

thread_local! {
    /// The address on the stack of this thread of the interpreter below which a sixteenth of it
    /// is left (see `mark_stack`); 0 on a thread that did not mark its stack.
    static STACK_MARK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Marks the stack of this thread, `bytes` long, as beginning here: the first thing a thread of
/// the interpreter does. A sixteenth of it is kept free at its end, which more than one step of
/// the recursion below takes between two looks: 64 MB of the stack of 1 GB.
pub(crate) fn mark_stack(bytes: usize) {
    let here = 0u8;
    let base = std::hint::black_box(&here) as *const u8 as usize;
    STACK_MARK.set(base.saturating_sub(bytes - bytes / 16));
}

/// The address of a local of the caller, a little below where its frame is.
#[inline(always)]
fn stack_here() -> usize {
    let here = 0u8;
    std::hint::black_box(&here) as *const u8 as usize
}

/// Whether no more than a sixteenth of the stack of this thread is left; never on a thread that
/// did not mark where its stack begins.
#[inline(always)]
fn stack_spent() -> bool {
    stack_here() < STACK_MARK.get()
}

/// `100000000` as `100 000 000`.
pub(crate) fn group_digits(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (position, digit) in digits.chars().enumerate() {
        if position > 0 && (digits.len() - position).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(digit);
    }
    out
}

/// How many atomic operations a fiber does before the turn goes to the next one that is ready;
/// `Atomic.spinLoop()` gives it at once.
const ATOMICS_PER_TURN: u64 = 64;

/// The functions `call_expr` makes itself; every other plain call is of a function of the
/// program.
const BUILT_IN_CALLS: [&str; 7] = ["print", "printError", "panic", "exit", "assert", "same", "swap"];

/// Where each file of the language's own module and of the packages is in the text: the code of
/// a library, which the program calls (choice 2285).
fn libraries(prog: &Program) -> Vec<(usize, usize)> {
    prog.files.iter().filter(|file| file.module == crate::source::STD_MODULE || !file.map.prefix.is_empty()).map(|file| (file.start, file.end)).collect()
}

/// Whether the place `at` is in the code of a library (see `libraries`).
fn in_library(libraries: &[(usize, usize)], at: usize) -> bool {
    libraries.iter().any(|&(start, end)| (start..end).contains(&at))
}

const _: () = assert!(usize::BITS >= 64, "the flags of a `flags enum : ulong` are kept in a usize");

impl<'a, 'e> Interp<'a, 'e> {
    /// The number of a variant of an enum with numbers: the const written for it, or one more
    /// than the variant above it, the first 0.
    fn variant_number(&mut self, owner: &str, index: usize, span: Span) -> Res<Value> {
        let decl = self.enums[owner];
        let (ty, _) = decl.numbers.expect("the checker reads numbers only of an enum that has them");
        let mut at = index;
        loop {
            match &decl.variants[at].number {
                Some(full) => {
                    let Value::Int(_, number) = *self.const_cell(full, span)?.borrow() else { unreachable!("the number is an integer") };
                    return Ok(Value::Int(ty, number + (index - at) as i128));
                }
                None if at == 0 => return Ok(Value::Int(ty, index as i128)),
                None => at -= 1,
            }
        }
    }

    /// The bits of the variants of a `flags enum`, in the order they are written. The bits of a
    /// set stand where the place of the variant of another enum does (`Value::Enum`), which
    /// holds the 64 bits of a `ulong` on the machines the interpreter is built for.
    fn flag_numbers(&mut self, owner: &str, span: Span) -> Res<Vec<usize>> {
        let count = self.enums[owner].variants.len();
        let mut numbers = Vec::with_capacity(count);
        for index in 0..count {
            let Value::Int(_, number) = self.variant_number(owner, index, span)? else { unreachable!("the number is an integer") };
            numbers.push(number as usize);
        }
        Ok(numbers)
    }

    /// Every bit a value of a `flags enum` may have.
    fn flag_bits(&mut self, owner: &str, span: Span) -> Res<usize> {
        Ok(self.flag_numbers(owner, span)?.into_iter().fold(0, |bits, number| bits | number))
    }

    /// The cell of a const, made the first time it is read.
    /// The value of a const or a static given an array of one value, `int[N]()` or
    /// `byte[16](255)`: the value and how many, without an item made for each (choice 2655).
    /// `None` for anything else, and for an array of structs or of enums, whose items are found
    /// as the program finds them.
    fn fill_const(&mut self, init: &'a Expr) -> Res<Option<ConstVal>> {
        let ExprKind::Array { args, items: None, .. } = &init.kind else { return Ok(None) };
        let mut counts = Vec::new();
        let mut item = &init.ty;
        while let Ty::Array(inner, count) = item {
            counts.push(*count);
            item = inner;
        }
        if counts.is_empty() {
            return Ok(None);
        }
        let one = match (args.first(), item) {
            (None, Ty::Int(ty)) => ConstVal::Int(*ty, 0),
            (None, Ty::Float(ty)) => ConstVal::Float(*ty, 0.0),
            (None, Ty::Bool) => ConstVal::Bool(false),
            (Some(value), Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char) => {
                let found = self.expr(value, &mut Frame { scopes: vec![Scope::default()], windows: Vec::new(), temps: Vec::new() })?;
                const_of(&owned(found))
            }
            _ => return Ok(None),
        };
        Ok(Some(counts.iter().rev().fold(one, |made, count| ConstVal::Fill(Box::new(made), *count))))
    }

    fn const_cell(&mut self, name: &str, span: Span) -> Res<Cell> {
        if let Some(found) = self.consts.cells.borrow().get(name) {
            return Ok(found.clone());
        }
        let value = match self.consts.given.get(name) {
            Some((_, found)) => value_of(found),
            None => {
                let init: &'a Expr = self.consts.inits[name];
                if self.consts.finding.borrow().iter().any(|each| each == name) {
                    let shown = |full: &str| full.split('#').next().map(|written| short_name(written).to_string()).unwrap_or_default();
                    let path: Vec<String> = self.consts.finding.borrow().iter().skip_while(|each| *each != name).map(|each| format!("`{}`", shown(each))).collect();
                    return Err(Diag::error(span, format!("the value of `{}` needs itself: {} -> `{}`", shown(name), path.join(" -> "), shown(name)))
                        .hint("a const is given a value that does not lead back to it")
                        .into());
                }
                self.consts.finding.borrow_mut().push(name.to_string());
                let found = self.expr(init, &mut Frame { scopes: vec![Scope::default()], windows: Vec::new(), temps: Vec::new() });
                self.consts.finding.borrow_mut().pop();
                owned(found?)
            }
        };
        let slot = cell(value);
        self.consts.cells.borrow_mut().insert(name.to_string(), slot.clone());
        Ok(slot)
    }

    /// The cell of a static: its value, found the first time it is used. A fiber that finds it
    /// being found by another waits for it, giving the turn away; one that finds it being found
    /// by itself, or by a fiber that waits for a static this one is finding, would wait forever,
    /// and panics.
    fn static_cell(&mut self, name: &str, span: Span) -> Res<Cell> {
        let shown = |full: &str| full.split('#').next().map(|written| short_name(written).to_string()).unwrap_or_default();
        loop {
            let state = self.consts.statics.borrow().get(name).cloned();
            match state {
                Some(StaticState::Found(slot)) => return Ok(slot),
                Some(StaticState::Finding(by)) => {
                    if by == self.me {
                        return Err(Diag::panic(span, format!("the value of `{}` needs itself: it is read while it is being found", shown(name)))
                            .note("the compiler follows the calls, not a function value, so the circle was found when the program ran")
                            .into());
                    }
                    // The fiber that finds it, the static that fiber waits for, the fiber that
                    // finds that one: back to this fiber is a circle of waits.
                    let mut at = by;
                    for _ in 0..self.consts.static_waits.borrow().len() {
                        let next = self.consts.static_waits.borrow().get(&at).cloned();
                        let Some(next) = next else { break };
                        let Some(StaticState::Finding(finder)) = self.consts.statics.borrow().get(&next).cloned() else { break };
                        if finder == self.me {
                            return Err(Diag::panic(span, format!("the value of `{}` is being found by another task, which waits for `{}`, which this task is finding", shown(name), shown(&next)))
                                .note("the compiler follows the calls, not a function value, so the circle was found when the program ran")
                                .into());
                        }
                        at = finder;
                    }
                    self.consts.static_waits.borrow_mut().insert(self.me, name.to_string());
                    let passed = self.hand_turn();
                    self.consts.static_waits.borrow_mut().remove(&self.me);
                    passed?;
                }
                None => {
                    if let Some(value) = self.consts.static_values.get(name) {
                        // An array of one value is as long as its type says, which may be more
                        // than the memory holds: a panic, as for an array made as the program
                        // runs, not an abort.
                        if let ConstVal::Fill(_, length) = value {
                            if filled_items(value).is_none_or(|items| Vec::<Cell>::new().try_reserve_exact(items).is_err()) {
                                return Err(Diag::panic(span, format!("there is no memory for an array of {length} items")).into());
                            }
                        }
                        // A static may be written, so its items get cells of their own (`byte_array`),
                        // or bytes of their own, which `value_of` made for it alone.
                        let found = value_of(value);
                        let slot = match &found {
                            Value::Array(items) if items.is_bytes() => cell(found),
                            _ => cell(fresh(&found)),
                        };
                        self.consts.statics.borrow_mut().insert(name.to_string(), StaticState::Found(slot.clone()));
                        return Ok(slot);
                    }
                    self.consts.statics.borrow_mut().insert(name.to_string(), StaticState::Finding(self.me));
                    let func = self.funcs[self.consts.static_inits[name]];
                    match self.call(func, None, Vec::new(), span) {
                        Ok(value) => {
                            let slot = cell(owned(value));
                            self.consts.statics.borrow_mut().insert(name.to_string(), StaticState::Found(slot.clone()));
                            return Ok(slot);
                        }
                        Err(stop) => {
                            self.consts.statics.borrow_mut().remove(name);
                            return Err(stop);
                        }
                    }
                }
            }
        }
    }

    /// Runs the `export` function numbered `number` for C, with the arguments whose addresses
    /// C gave, and writes what it gives where C has room for it.
    fn entered(&mut self, number: usize, args: *mut *mut std::ffi::c_void, ret: *mut std::ffi::c_void) {
        let (name, params, gives) = self.io.ffi.export(number).clone();
        let func = self.funcs[name.as_str()];
        // The call of C gave the turn away: the function takes it back while it runs. One
        // that comes while the run ends (another task stopped it) still runs: C cannot be
        // unwound through, and the fiber unwinds when the call of C returns.
        let left = LEFT.with(|cell| cell.borrow_mut().take());
        if let Some(Leave { id, done }) = &left {
            done.tell(*id);
            let state = self.io.sched.lock();
            let mut state = self.io.sched.wait_turn(state, self.me);
            state.outside.remove(&self.me);
            match Sched::resume(&mut state, self.me) {
                Ok(()) | Err(Unwind::Abandon) => {}
                Err(Unwind::Stop(stop)) => {
                    drop(state);
                    self.die(*stop);
                }
                Err(_) => unreachable!("the turn comes back with a stop or the end of the run"),
            }
        }
        // What C wrote into its `stdout` comes before what the function prints, and what it
        // printed before what C writes after it returns (as compiled code has them, 1545).
        c_stdio_flush();
        self.run_entered(func, &params, &gives, args, ret);
        let _ = self.flush_out();
        let Some(left) = left else { return };
        {
            let mut state = self.io.sched.lock();
            if state.ending {
                // The fiber that ends the run gets the turn back at once; this one takes it
                // again when the call of C returns, and unwinds.
                state.thread = Some(Thread::take());
                Sched::give(&mut state, 0);
                LEFT.with(|cell| *cell.borrow_mut() = Some(left));
                return;
            }
        }
        match self.c_leave(func.name_span) {
            Ok(left) => LEFT.with(|cell| *cell.borrow_mut() = left),
            Err(Unwind::Stop(stop)) => self.die(*stop),
            Err(_) => unreachable!("giving the turn away stops the run or not"),
        }
    }

    /// Runs the `export` function `func` for C: its arguments from `args`, what it gives into
    /// `ret`.
    fn run_entered(&mut self, func: &'a Func, params: &[Ty], gives: &Ty, args: *mut *mut std::ffi::c_void, ret: *mut std::ffi::c_void) {
        let mut values = Vec::new();
        let mut lent = Vec::new();
        for (position, ty) in params.iter().enumerate() {
            // SAFETY: the stub gives the address of each argument, as the C type of its parameter.
            let at = unsafe { *args.add(position) } as usize;
            let value = match ty {
                // C's `const char*`: the text up to its zero byte, copied for the call.
                Ty::Read(inner) if **inner == Ty::CString => {
                    // SAFETY: the stub keeps the pointer C gave at `at`.
                    let address = unsafe { (at as *const usize).read() };
                    match address {
                        0 => Err(Diag::panic(func.name_span, format!("C gave `null` to `{}`, which takes a `read CString`", short_name(&func.name)))),
                        // SAFETY: C promises a text that ends in a zero byte.
                        _ => Ok(Value::Borrow(cell(Value::CStr(Rc::new(unsafe { std::ffi::CStr::from_ptr(address as *const std::ffi::c_char) }.to_owned()))))),
                    }
                }
                Ty::Ptr(_) | Ty::Nullable(_) | Ty::Read(_) | Ty::Ref(_) => {
                    // SAFETY: a value C holds is passed as an address, which the stub keeps at `at`.
                    let address = unsafe { (at as *const usize).read() };
                    self.handle_in(func, ty, address, &mut lent)
                }
                _ => load(at, ty, self.plain, func.name_span),
            };
            match value {
                Ok(value) => values.push(value),
                Err(diag) => self.die(Stop::Diag(diag)),
            }
        }
        let result = self.call(func, None, values, func.name_span);
        {
            let mut handles = self.io.handles.borrow_mut();
            for address in lent {
                if let Some(handle) = handles.get_mut(&address) {
                    handle.lent = if handle.lent < 0 { 0 } else { handle.lent - 1 };
                }
            }
        }
        match result {
            Ok(value) => match gives {
                Ty::Void => {}
                Ty::Ptr(inner) | Ty::Nullable(inner) => {
                    let address = match strip(value) {
                        Value::Ptr(held) => {
                            let address = Rc::as_ptr(&held) as usize;
                            let ty = match inner.as_ref() {
                                Ty::Ptr(target) => (**target).clone(),
                                other => other.clone(),
                            };
                            self.io.handles.borrow_mut().insert(address, Handle { value: held, ty, lent: 0, lent_to: String::new() });
                            address
                        }
                        _ => 0,
                    };
                    // SAFETY: `ret` has room for the address C is given.
                    unsafe { (ret as *mut usize).write(address) };
                }
                _ => store(ret as usize, gives, &value, self.plain),
            },
            Err(Unwind::Stop(stop)) => self.die(*stop),
            Err(_) => unreachable!("`return` ends at its call, `break` and `continue` at their loop"),
        }
    }

    /// The value of SG C gives an `export` function by its address: taken back for a `T*`,
    /// lent for a `read T` or a `ref T`. An address the interpreter did not give for a value
    /// of that type, one given back already, and one lent in a way the borrow rules forbid,
    /// are panics. What is lent is put in `lent`, to be given back when the call ends.
    fn handle_in(&self, func: &Func, ty: &Ty, address: usize, lent: &mut Vec<usize>) -> Result<Value, Diag> {
        let name = short_name(&func.name);
        let (target, owned, nullable, writes) = match ty {
            Ty::Nullable(inner) => match inner.as_ref() {
                Ty::Ptr(target) => (target.as_ref(), true, true, false),
                other => unreachable!("the checker gives C a `T*?`, not a `{other}?`"),
            },
            Ty::Ptr(target) => (target.as_ref(), true, false, false),
            Ty::Read(target) => (target.as_ref(), false, false, false),
            Ty::Ref(target) => (target.as_ref(), false, false, true),
            other => unreachable!("C gives a value of SG as `T*`, `read T` or `ref T`, not `{other}`"),
        };
        let span = func.name_span;
        if address == 0 {
            if nullable {
                return Ok(Value::Null);
            }
            let diag = Diag::panic(span, format!("C gave `null` to `{name}`, which takes a `{ty}`"));
            return Err(match owned {
                true => diag.hint(format!("a parameter C may give `null` is written `{target}*?`")),
                false => diag,
            });
        }
        let mut handles = self.io.handles.borrow_mut();
        let Some(handle) = handles.get_mut(&address) else {
            return Err(Diag::panic(span, format!("C gave `{name}` an address that holds no `{target}`"))
                .note("C gives back what an `export` function gave it as a `T*`, until it is given back to one that takes the `T*`"));
        };
        if handle.ty != *target {
            return Err(Diag::panic(span, format!("C gave `{name}` a `{}` where it takes a `{target}`", handle.ty)));
        }
        if handle.lent != 0 && (owned || writes || handle.lent < 0) {
            let how = if handle.lent < 0 { "changes" } else { "reads" };
            return Err(Diag::panic(span, format!("C gave `{name}` a `{target}` that a call of `{}` in progress {how}", handle.lent_to))
                .note("while a call of C borrows a value of SG, the rules of borrowing hold for it as in SG"));
        }
        if owned {
            let handle = handles.remove(&address).expect("found above");
            return Ok(Value::Ptr(handle.value));
        }
        if handle.lent == 0 {
            handle.lent_to = name.to_string();
        }
        handle.lent = if writes { -1 } else { handle.lent + 1 };
        lent.push(address);
        Ok(Value::Borrow(handle.value.clone()))
    }

    /// Ends the process from inside a function C called, where nothing can be unwound: what
    /// was printed goes out, then the panic or the error, shown as at the end of a run.
    fn die(&self, stop: Stop) -> ! {
        ending();
        crate::sys::terminal_back();
        if let Ok(mut out) = self.io.out.try_borrow_mut() {
            let _ = out.flush();
        }
        crate::tell_at_end(&stop, self.io.sources);
        let code = match stop {
            Stop::Diag(_) | Stop::Errors(_) | Stop::Failed(_) | Stop::OutputFailed(_) | Stop::TestsFailed | Stop::Panicked => 1,
            Stop::Exit(code) => i32::from(code),
            Stop::OutputClosed => 0,
        };
        std::process::exit(code)
    }

    /// Waits for the tasks that nothing holds any more: a function that ended with an error
    /// left them (the checker lets every other exit go only after they are waited for). What
    /// they give is dropped; the error that ended the function is the one that counts.
    fn unwaited(&mut self) -> Res<()> {
        while let Some(at) = self.started.iter().position(|task| Rc::strong_count(task) == 1) {
            self.tell_untold();
            let task = self.started.remove(at);
            let started = task.borrow().started;
            // It is let go first, so that a wait in it that can say so ends (1691).
            Sched::cut(&mut self.io.sched.lock(), &task);
            self.await_task(&task, started)?;
        }
        Ok(())
    }

    /// The panic that ends this fiber's task alone, told now if it was not: before anything runs
    /// as it unwinds, as compiled code tells it where it panics. A panic tells which task, as one
    /// that ends the run does (see `start_fiber`).
    fn tell_untold(&mut self) {
        let Some(mut diag) = UNTOLD.with(|untold| untold.borrow_mut().take()) else { return };
        if diag.related.is_none() {
            if let Some((started, name)) = FIBER_TASK.with(|task| task.borrow().as_ref().map(|(_, started, name)| (*started, name.clone()))) {
                diag = diag.related(started, format!("in the task `{}` started here", short_name(&name)));
            }
        }
        let text = diag.render_in(self.io.sources);
        if self.in_test {
            self.io.test_err.borrow_mut().push_str(&text);
            return;
        }
        // Nothing can be told when the standard error cannot be written, and the task ends the
        // same way.
        let _ = self.flush_out();
        let _ = self.io.world.borrow_mut().err.write_all(text.as_bytes());
    }

    /// Whether this fiber's task was let go by an exit with an error (1691).
    fn cut_now(&self) -> bool {
        self.io.sched.lock().cut_fibers.contains(&self.me)
    }

    /// This fiber waits for `tasks`: a task let go lets them go too (1691), now if it has been
    /// let go already, or when it is.
    fn awaits(&self, tasks: &[Rc<RefCell<Task>>]) {
        let mut state = self.io.sched.lock();
        state.awaiting.insert(self.me, tasks.iter().map(Rc::downgrade).collect());
        if state.cut_fibers.contains(&self.me) {
            for task in tasks {
                Sched::cut(&mut state, task);
            }
        }
    }

    /// Waits for a task, `wait` and `await` alike, and gives what its function returned. A
    /// task of `Task.run` starts here; the others are running already, or are timers.
    fn await_task(&mut self, task: &Rc<RefCell<Task>>, at: Span) -> Res<Value> {
        self.started.retain(|other| !Rc::ptr_eq(other, task));
        loop {
            let state = std::mem::replace(&mut task.borrow_mut().state, TaskState::Running);
            match state {
                TaskState::Done(value) => return Ok(value.expect("a task is waited for once")),
                TaskState::Panicked => return Err(repanic()),
                TaskState::Lazy(name, args) => {
                    task.borrow_mut().waiters.push(self.me);
                    let func = self.funcs[&*name];
                    self.start_fiber(task, func, None, args, false)?;
                }
                TaskState::Running => {
                    task.borrow_mut().waiters.push(self.me);
                    self.awaits(std::slice::from_ref(task));
                    let waited = self.io.sched.block(self.me, at);
                    self.io.sched.lock().awaiting.remove(&self.me);
                    waited?;
                }
            }
        }
    }

    /// `Task.whenAll(tasks)`: waits for the tasks one after the other, in the order of the
    /// list, which is left empty; a task of `Task.run` runs when its turn comes. Gives an ended
    /// task of what they gave, as a list unless they give nothing.
    fn when_all(&mut self, list: &Rc<Items>, gives: bool, at: Span) -> Res<Value> {
        let items = std::mem::take(&mut *list.cells_mut());
        let mut values = Vec::with_capacity(items.len());
        for item in items {
            let Value::Task(task) = item.borrow().clone() else { unreachable!("a list of tasks") };
            values.push(cell(self.await_task(&task, at)?));
        }
        let value = if gives { Value::List(Items::of(values)) } else { Value::Void };
        Ok(self.ended_task(value, at))
    }

    /// `Task.whenAny(ref tasks)`: the first task of the list that has ended is taken out of it,
    /// and an ended task of what it gave is given. When none has, this fiber waits for all of
    /// them at once; when one of them is a task of `Task.run` that has not run, the first such
    /// runs now, as if it were waited for. An empty list is a panic: nothing could end.
    fn when_any(&mut self, list: &Rc<Items>, at: Span) -> Res<Value> {
        if list.cells().is_empty() {
            return Err(Diag::panic(at, "`Task.whenAny` is given an empty list, so no task could end").into());
        }
        loop {
            let tasks: Vec<Rc<RefCell<Task>>> = list
                .cells()
                .iter()
                .map(|item| match &*item.borrow() {
                    Value::Task(task) => task.clone(),
                    _ => unreachable!("a list of tasks"),
                })
                .collect();
            if let Some(first) = tasks.iter().position(|task| matches!(task.borrow().state, TaskState::Done(_))) {
                list.cells_mut().remove(first);
                let value = self.await_task(&tasks[first], at)?;
                return Ok(self.ended_task(value, at));
            }
            for task in &tasks {
                let mut task = task.borrow_mut();
                if matches!(task.state, TaskState::Running) {
                    task.waiters.push(self.me);
                }
            }
            self.awaits(&tasks);
            let lazy = tasks.iter().find(|task| matches!(task.borrow().state, TaskState::Lazy(..)));
            let waited = match lazy {
                Some(task) => {
                    let TaskState::Lazy(name, args) = std::mem::replace(&mut task.borrow_mut().state, TaskState::Running) else { unreachable!("just seen") };
                    task.borrow_mut().waiters.push(self.me);
                    let func = self.funcs[&*name];
                    self.start_fiber(task, func, None, args, false).map(|_| ())
                }
                None => self.io.sched.block(self.me, at),
            };
            // Only the first end counts: this fiber no longer waits for the others, and is not
            // made ready again by one that ended at the same time.
            for task in &tasks {
                task.borrow_mut().waiters.retain(|fiber| *fiber != self.me);
            }
            {
                let mut state = self.io.sched.lock();
                state.ready.retain(|fiber| *fiber != self.me);
                state.awaiting.remove(&self.me);
            }
            waited?;
        }
    }

    /// The methods of a `TaskGroup`. `add` takes the task; `count`, `whenRoom` and `whenAll`
    /// first let go of the tasks that have ended.
    fn group(&mut self, call: GroupCall, told: bool, recv: &'a Expr, args: &'a [Expr], at: Span, frame: &mut Frame) -> Res<Value> {
        let Value::Group(group) = owned(self.expr(recv, frame)?) else { unreachable!("the checker calls these on a group") };
        match call {
            GroupCall::Add => {
                let grouping = self.grouping.replace(args[0].span);
                let given = self.expr(&args[0], frame);
                self.grouping = grouping;
                let Value::Task(task) = strip(given?) else { unreachable!("the checker gives `add` a task") };
                task.borrow_mut().bounded = true;
                group.borrow_mut().tasks.push(task);
                Ok(Value::Void)
            }
            GroupCall::Count => {
                self.group_ended(&group);
                Ok(Value::Int(IntTy::Nint, group.borrow().tasks.len() as i128))
            }
            GroupCall::WhenRoom | GroupCall::WhenAll => {
                let source = match told {
                    true => Some(self.token(&args[0], frame)?),
                    false => None,
                };
                self.group_wait(&group, call == GroupCall::WhenAll, source, at)
            }
            GroupCall::New(_) => unreachable!("a function of the type"),
        }
    }

    /// The tasks of the group that have ended are let go of, and what they gave is dropped.
    fn group_ended(&mut self, group: &Rc<RefCell<Group>>) {
        let over = |task: &Rc<RefCell<Task>>| matches!(task.borrow().state, TaskState::Done(_) | TaskState::Panicked);
        let ended: Vec<Rc<RefCell<Task>>> = group.borrow().tasks.iter().filter(|task| over(task)).cloned().collect();
        if ended.is_empty() {
            return;
        }
        group.borrow_mut().tasks.retain(|task| !over(task));
        for task in ended {
            self.started.retain(|other| !Rc::ptr_eq(other, &task));
            task.borrow_mut().state = TaskState::Done(None);
        }
    }

    /// `group.whenRoom()` (fewer tasks than the limit run) and `group.whenAll()` (none runs), as
    /// a task that has ended. With a token (`told`): `whenRoom` gives `Error(Cancelled)` once it
    /// is cancelled, or once this task is let go (1691); `whenAll` then lets the group's tasks go
    /// and still waits for them (1718), and gives `Error(Cancelled)` after.
    fn group_wait(&mut self, group: &Rc<RefCell<Group>>, all: bool, told: Option<Option<Rc<RefCell<Cancel>>>>, at: Span) -> Res<Value> {
        let source = told.clone().flatten();
        let mut let_go = false;
        loop {
            self.group_ended(group);
            let (running, limit) = (group.borrow().tasks.len(), group.borrow().limit);
            let stop = told.is_some() && (source.as_ref().is_some_and(|source| source.borrow().cancelled) || self.cut_now());
            let done = match all {
                true => running == 0,
                false => limit.is_none_or(|limit| running < limit),
            };
            if done || (stop && !all) {
                let value = match told {
                    Some(_) if (all && let_go) || (!all && !done) => failed(cancelled()),
                    Some(_) => ok(Value::Void),
                    None => Value::Void,
                };
                return Ok(self.ended_task(value, at));
            }
            let tasks = group.borrow().tasks.clone();
            if stop && !let_go {
                let_go = true;
                let mut state = self.io.sched.lock();
                for task in &tasks {
                    Sched::cut(&mut state, task);
                }
                continue;
            }
            for task in &tasks {
                let mut task = task.borrow_mut();
                if matches!(task.state, TaskState::Running) {
                    task.waiters.push(self.me);
                }
            }
            self.awaits(&tasks);
            let lazy = tasks.iter().find(|task| matches!(task.borrow().state, TaskState::Lazy(..)));
            let waited = match lazy {
                Some(task) => {
                    let TaskState::Lazy(name, args) = std::mem::replace(&mut task.borrow_mut().state, TaskState::Running) else { unreachable!("just seen") };
                    task.borrow_mut().waiters.push(self.me);
                    let func = self.funcs[&*name];
                    self.start_fiber(task, func, None, args, false).map(|_| ())
                }
                None => {
                    // A cancel wakes this fiber to look again, once (the group lets go of its
                    // tasks then, and waits for them as it would without a token).
                    if told.is_some() && !let_go {
                        self.io.sched.lock().group_waits.insert(self.me);
                        if let Some(source) = &source {
                            source.borrow_mut().waits.push(self.me);
                        }
                    }
                    self.io.sched.block(self.me, at)
                }
            };
            for task in &tasks {
                task.borrow_mut().waiters.retain(|fiber| *fiber != self.me);
            }
            if let Some(source) = &source {
                source.borrow_mut().waits.retain(|fiber| *fiber != self.me);
            }
            {
                let mut state = self.io.sched.lock();
                state.ready.retain(|fiber| *fiber != self.me);
                state.awaiting.remove(&self.me);
                state.group_waits.remove(&self.me);
            }
            waited?;
        }
    }

    /// `x.m(args)` of a method of the program. An async method called without `await` (`here`
    /// false) starts as a task, as an async function does.
    #[allow(clippy::too_many_arguments)]
    /// `owner`: the type the method is of; none for a call through an interface, where it is
    /// the type of the value the receiver holds.
    fn method_call(&mut self, expr: &'a Expr, recv: &'a Expr, owner: Option<&str>, name: &str, this: This, whole: bool, args: &'a [Expr], frame: &mut Frame, here: bool) -> Res<Value> {
        // The receiver is lent or handed over without `read` / `ref` at the call.
        let mark = self.guards.len();
        let temps = frame.temps.len();
        let mut target = self.place(recv, frame)?;
        // A receiver with no name handed over is the method's alone: it ends where the method
        // does, not with the statement.
        let made = frame.temps.len() > temps && frame.temps.last().is_some_and(|last| Rc::ptr_eq(last, &target));
        // An owner with no name (`make().name()`, with `make` giving a `T*`): what it owns is
        // handed over with it, and ends where the method does, as in compiled code (choice 2930).
        let mut owner_made = made;
        // `read FolderRef this`: the method takes the value that holds the struct.
        loop {
            let next = match &*target.borrow() {
                Value::Shared(_) if whole => None,
                value => {
                    // Along an owner the value is its own; along a borrow or a `shared` value
                    // it is someone else's.
                    owner_made &= !matches!(value, Value::Borrow(_) | Value::Shared(_));
                    behind(value)
                }
            };
            let Some(inner) = next else { break };
            target = inner;
        }
        // A value of an interface is the value and its type, and the method is found by name.
        let func = match owner {
            Some(owner) => self.methods[owner][name],
            None => match &*target.borrow() {
                Value::Struct(owner, _) | Value::Enum(owner, ..) => self.methods[&**owner][name],
                _ => unreachable!("a value of an interface is of a struct, a union or an enum that has it"),
            },
        };
        let lent = self.guards.len();
        let this = match this {
            // A receiver handed over leaves its place empty, as an argument does.
            This::Value if recv.moved && matches!(&*target.borrow(), Value::Struct(..)) => target.replace(Value::Null),
            // And so does the value an `IShape*` owned.
            This::Value if recv.moved && owner.is_none() => target.replace(Value::Null),
            This::Value if made && frame.temps.last().is_some_and(|last| Rc::ptr_eq(last, &target)) => target.replace(Value::Null),
            This::Value if owner_made => target.replace(Value::Null),
            This::Value => fresh(&target.borrow()),
            This::Read | This::Ref => Value::Borrow(target),
        };
        let values = self.values(args, frame)?;
        self.change_reserved(mark..lent)?;
        match func.is_async && !here {
            true => self.start_async(func, Some(this), values, expr.span),
            false => self.call(func, Some(this), values, expr.span),
        }
    }

    /// `f(x)` of an async function `f`, without `await`: the task starts now and runs until it
    /// first waits, then this fiber goes on, as in C#.
    fn start_async(&mut self, func: &'a Func, this: Option<Value>, args: Vec<Value>, at: Span) -> Res<Value> {
        let bounded = bounded_now() || self.grouping == Some(at);
        let task = Rc::new(RefCell::new(Task { state: TaskState::Running, started: at, waiters: Vec::new(), fiber: None, bounded }));
        self.started.push(task.clone());
        let fiber = self.start_fiber(&task, func, this, args, true)?;
        task.borrow_mut().fiber = Some(fiber);
        Ok(Value::Task(task))
    }

    /// `Task.delay(ms)`: a task that ends when the clock of the run has gone that far. With
    /// a token (`told`), it ends early when the token is cancelled, at once when it already
    /// is, and says which way it ended.
    fn delay(&mut self, ms: i128, told: Option<Option<Rc<RefCell<Cancel>>>>, at: Span) -> Res<Value> {
        if ms < 0 {
            let token = if told.is_some() { ", token" } else { "" };
            return Err(Diag::panic(at, format!("`Task.delay({ms}{token})`: a delay is not negative")).into());
        }
        let task = Rc::new(RefCell::new(Task { state: TaskState::Running, started: at, waiters: Vec::new(), fiber: None, bounded: false }));
        self.started.push(task.clone());
        let source = told.clone().flatten();
        if source.as_ref().is_some_and(|source| source.borrow().cancelled) || (told.is_some() && self.cut_now()) {
            task.borrow_mut().state = TaskState::Done(Some(failed(cancelled())));
            return Ok(Value::Task(task));
        }
        let mut state = self.io.sched.lock();
        let key = (state.now + ms as u64, state.made);
        state.made += 1;
        let token = told.map(|_| source.as_ref().map_or_else(std::rc::Weak::new, Rc::downgrade));
        state.timers.insert(key, (Instant::now() + Duration::from_millis(ms as u64), Timer::Delay { task: Rc::downgrade(&task), token }));
        drop(state);
        if let Some(source) = source {
            source.borrow_mut().delays.push(key);
        }
        Ok(Value::Task(task))
    }

    /// `CancellationSource.after(ms)`: a source that the clock of the run cancels.
    fn source_after(&mut self, ms: i128, at: Span) -> Res<Value> {
        if ms < 0 {
            return Err(Diag::panic(at, format!("`CancellationSource.after({ms})`: a time is not negative")).into());
        }
        let source = Rc::new(RefCell::new(Cancel::default()));
        self.cancel_after(&source, ms);
        Ok(Value::Source(source))
    }

    /// The source is cancelled `ms` milliseconds from now, on the clock of the run, in place of
    /// the time it was given before; a cancelled source stays as it is.
    fn cancel_after(&mut self, source: &Rc<RefCell<Cancel>>, ms: i128) {
        if source.borrow().cancelled {
            return;
        }
        let mut state = self.io.sched.lock();
        if let Some(before) = source.borrow_mut().clock.take() {
            state.timers.remove(&before);
        }
        // No time at all cancels it now, as compiled code does.
        if ms == 0 {
            Sched::cancel(&mut state, source);
            return;
        }
        let key = (state.now + ms as u64, state.made);
        state.made += 1;
        state.timers.insert(key, (Instant::now() + Duration::from_millis(ms as u64), Timer::Cancel(Rc::downgrade(source))));
        source.borrow_mut().clock = Some(key);
    }

    /// Whether the token given to an async method, if one was, is cancelled, or the task was let
    /// go by an exit with an error (1692): the method gives `IoError.Cancelled` and does nothing.
    fn cancelled(&mut self, token: Option<&'a Expr>, frame: &mut Frame) -> Res<bool> {
        let told = match token {
            Some(token) => self.token(token, frame)?.is_some_and(|source| source.borrow().cancelled),
            None => false,
        };
        Ok(told || self.cut_now())
    }

    /// The methods of the ends of a channel. One that waits gives its value in a `Result`
    /// when a token is given (`told`), `Error(Cancelled)` when the token cuts the wait short.
    fn chan(&mut self, call: ChanCall, told: bool, recv: &'a Expr, args: &'a [Expr], at: Span, frame: &mut Frame) -> Res<Value> {
        let Value::Chan(end) = owned(self.expr(recv, frame)?) else { unreachable!("the checker calls these on an end of a channel") };
        let item = match call {
            ChanCall::Send => Some(strip(self.expr(&args[0], frame)?)),
            _ => None,
        };
        let source = match told {
            true => self.token(&args[usize::from(call == ChanCall::Send)], frame)?,
            false => None,
        };
        let done = match call {
            ChanCall::Sender => return Ok(Value::Chan(ChanEnd::new(&end.chan, true))),
            ChanCall::Clone => return Ok(Value::Chan(ChanEnd::new(&end.chan, end.sends))),
            ChanCall::Send => self.send(&end.chan, item.expect("computed above"), source.as_ref(), told, at)?,
            ChanCall::Receive => self.receive(&end.chan, source.as_ref(), told, at)?,
        };
        Ok(match (done, told) {
            (Ok(value), false) => value,
            (Ok(value), true) => ok(value),
            (Err(()), _) => failed(cancelled()),
        })
    }

    /// `sender.send(item)`: `true` once the item is in the channel, waiting while it is full;
    /// `false` when no end receives any more, and the item ends here. `Err` when the token is
    /// cancelled first: a channel with room takes the item all the same.
    fn send(&mut self, chan: &Rc<Chan>, item: Value, source: Option<&Rc<RefCell<Cancel>>>, told: bool, at: Span) -> Res<Result<Value, ()>> {
        // An item the channel does not take ends here, as in compiled code: its `dispose` runs
        // before the call gives its answer.
        loop {
            if chan.receivers.get() == 0 {
                drop(item);
                self.disposals()?;
                return Ok(Ok(Value::Bool(false)));
            }
            if chan.items.borrow().len() < chan.room {
                chan.items.borrow_mut().push_back(item);
                return Ok(Ok(Value::Bool(true)));
            }
            if self.chan_wait(chan, true, source, told, at)? {
                drop(item);
                self.disposals()?;
                return Ok(Err(()));
            }
        }
    }

    /// `channel.receive()`: the first item, waiting while there is none; `null` once no end
    /// sends any more and nothing is left. `Err` when the token is cancelled first: an item
    /// that is there is taken all the same.
    fn receive(&mut self, chan: &Rc<Chan>, source: Option<&Rc<RefCell<Cancel>>>, told: bool, at: Span) -> Res<Result<Value, ()>> {
        loop {
            if let Some(item) = chan.items.borrow_mut().pop_front() {
                return Ok(Ok(item));
            }
            if chan.senders.get() == 0 {
                return Ok(Ok(Value::Null));
            }
            if self.chan_wait(chan, false, source, told, at)? {
                return Ok(Err(()));
            }
        }
    }

    /// This fiber waits until the channel may let it go on, or the token is cancelled: gives
    /// whether the token cut the wait short. A fiber woken looks at the channel again, since
    /// another may have taken what woke it.
    fn chan_wait(&mut self, chan: &Rc<Chan>, sends: bool, source: Option<&Rc<RefCell<Cancel>>>, told: bool, at: Span) -> Res<bool> {
        let cancelled = |this: &Self, source: Option<&Rc<RefCell<Cancel>>>| source.is_some_and(|source| source.borrow().cancelled) || (told && this.cut_now());
        if cancelled(self, source) {
            return Ok(true);
        }
        // What a task of `Task.run` that has not started yet does may end the wait.
        self.start_lazy()?;
        if chan.ready(sends) {
            return Ok(false);
        }
        if cancelled(self, source) {
            return Ok(true);
        }
        if let Some(source) = source {
            source.borrow_mut().waits.push(self.me);
        }
        self.io.sched.lock().chan_waits.push(ChanWait { fiber: self.me, chan: chan.clone(), sends, select: Vec::new(), told });
        let waited = self.io.sched.block(self.me, at);
        if let Some(source) = source {
            source.borrow_mut().waits.retain(|fiber| *fiber != self.me);
        }
        let cut = {
            let mut state = self.io.sched.lock();
            state.chan_waits.retain(|wait| wait.fiber != self.me);
            state.cut.remove(&self.me)
        };
        waited?;
        Ok(cut)
    }

    /// The source a token argument looks at; `None` for `CancellationToken.None`.
    fn token(&mut self, arg: &'a Expr, frame: &mut Frame) -> Res<Option<Rc<RefCell<Cancel>>>> {
        match owned(self.expr(arg, frame)?) {
            Value::Token(source) => Ok(source),
            _ => unreachable!("the checker makes it a token"),
        }
    }

    /// An atomic operation, or a function of `Atomic`. One task runs at a time, so each is
    /// one step whatever its order, and every order acts as `SequentiallyConsistent`. The turn
    /// changes hands at `Atomic.spinLoop()` and every `ATOMICS_PER_TURN` operations, so that a
    /// task that spins waiting for a value lets the one that writes it run.
    fn atomic(&mut self, op: AtomicOp, recv: Option<&'a Expr>, args: &'a [Expr], span: Span, frame: &mut Frame) -> Res<Value> {
        match op {
            AtomicOp::Fence | AtomicOp::CompilerFence => return Ok(Value::Void),
            AtomicOp::SpinLoop => {
                self.pass_turn()?;
                return Ok(Value::Void);
            }
            _ => {}
        }
        let recv = recv.expect("an atomic operation has a value it works on");
        // What lies in raw memory is written there; anything else is the cell of the value,
        // through the borrows, pointers and owners on the way.
        let spot = match recv.in_raw_memory() {
            true => Err(self.raw_place(recv, "written", frame)?),
            false => {
                let mut at = self.place(recv, frame)?;
                loop {
                    let next = match &*at.borrow() {
                        Value::Borrow(inner) | Value::Ptr(inner) => inner.clone(),
                        Value::Shared(held) => held.value.clone(),
                        _ => break,
                    };
                    at = next;
                }
                Ok(at)
            }
        };
        let values = self.values(args, frame)?.into_iter().map(strip).collect::<Vec<Value>>();
        // The value is known by the address of its cell, or by its address in raw memory.
        let key = match &spot {
            Ok(at) => Rc::as_ptr(at) as usize,
            Err(raw) => raw.at.addr,
        };
        match op {
            // The fiber sleeps until a notify of the value, and looks again: it goes on only
            // when the value is not `old`.
            AtomicOp::Wait => loop {
                // What a task of `Task.run` that has not started yet does may change it: such a
                // task runs until it waits, so the value is read after it.
                self.start_lazy()?;
                let now = match &spot {
                    Ok(at) => strip(at.borrow().clone()),
                    Err(raw) => raw.read(self.plain, span)?,
                };
                if !same_bits(&now, &values[0]) {
                    return Ok(Value::Void);
                }
                self.io.sched.lock().atomic_waits.push((self.me, key));
                let waited = self.io.sched.block(self.me, span);
                self.io.sched.lock().atomic_waits.retain(|(fiber, _)| *fiber != self.me);
                waited?;
            },
            AtomicOp::NotifyOne | AtomicOp::NotifyAll => {
                let mut state = self.io.sched.lock();
                let mut woken = Vec::new();
                state.atomic_waits.retain(|(fiber, on)| {
                    let wakes = *on == key && (op == AtomicOp::NotifyAll || woken.is_empty());
                    if wakes {
                        woken.push(*fiber);
                    }
                    !wakes
                });
                state.ready.extend(woken);
                return Ok(Value::Void);
            }
            _ => {}
        }
        // A hand-over costs a wake of a thread, so the turn goes every so many operations: a
        // loop that spins on a value does at least one in each round.
        self.atomics = self.atomics.wrapping_add(1);
        if self.atomics.is_multiple_of(ATOMICS_PER_TURN) {
            self.pass_turn()?;
        }
        let old = match &spot {
            Ok(at) => strip(at.borrow().clone()),
            Err(raw) => raw.read(self.plain, span)?,
        };
        let (new, gives) = match op {
            AtomicOp::Load => (None, old),
            AtomicOp::Store => (Some(values[0].clone()), Value::Void),
            AtomicOp::Exchange => (Some(values[0].clone()), old),
            AtomicOp::CompareExchange(_) => match same_bits(&old, &values[0]) {
                true => (Some(values[1].clone()), ok(old)),
                false => (None, failed(old)),
            },
            AtomicOp::FetchAdd(wrapping) | AtomicOp::FetchSub(wrapping) => {
                let add = matches!(op, AtomicOp::FetchAdd(_));
                let new = match (&old, &values[0]) {
                    (Value::Int(ty, a), Value::Int(_, b)) => {
                        let sum = if add { a + b } else { a - b };
                        if !wrapping && !ty.fits(sum) {
                            let (sign, other) = if add { ("+", "Add") } else { ("-", "Sub") };
                            return Err(Diag::panic(span, format!("overflow: {a} {sign} {b} does not fit in {}", ty.name()))
                                .hint(format!("`wrappingFetch{other}` wraps around"))
                                .into());
                        }
                        Value::Int(*ty, ty.wrap(sum))
                    }
                    _ => binary(if add { BinOp::Add } else { BinOp::Sub }, old.clone(), values[0].clone(), span)?,
                };
                (Some(new), old)
            }
            AtomicOp::FetchAnd | AtomicOp::FetchOr | AtomicOp::FetchXor => {
                let new = match (&old, &values[0]) {
                    (Value::Bool(a), Value::Bool(b)) => Value::Bool(match op {
                        AtomicOp::FetchAnd => a & b,
                        AtomicOp::FetchOr => a | b,
                        _ => a ^ b,
                    }),
                    (Value::Int(ty, a), Value::Int(_, b)) => Value::Int(*ty, ty.wrap(match op {
                        AtomicOp::FetchAnd => a & b,
                        AtomicOp::FetchOr => a | b,
                        _ => a ^ b,
                    })),
                    _ => unreachable!("the checker takes the bits of integers and of `bool`"),
                };
                (Some(new), old)
            }
            AtomicOp::FetchMax | AtomicOp::FetchMin => {
                let new = match (&old, &values[0]) {
                    (Value::Int(ty, a), Value::Int(_, b)) => Value::Int(*ty, if op == AtomicOp::FetchMax { *a.max(b) } else { *a.min(b) }),
                    _ => unreachable!("the checker takes the larger and the smaller of integers"),
                };
                (Some(new), old)
            }
            AtomicOp::Fence | AtomicOp::CompilerFence | AtomicOp::SpinLoop | AtomicOp::Wait | AtomicOp::NotifyOne | AtomicOp::NotifyAll => unreachable!("handled above"),
        };
        if let Some(new) = new {
            match &spot {
                Ok(at) => *at.borrow_mut() = new,
                Err(raw) => {
                    raw.write(&new, self.plain);
                    windows_in(self.plain, span)?;
                }
            }
        }
        Ok(gives)
    }

    /// `lock ... when`: the condition is computed with the values locked; while it fails, this
    /// fiber lets them go and waits until a `lock` block on one of them ends, then looks again.
    /// A fiber that is the only owner of every value waits for what nobody could change: a panic.
    /// With a token (`source`: `Some(None)` for `CancellationToken.None`), gives `true` when the
    /// token is cancelled before the condition holds: the condition is looked at first, so a
    /// condition that holds runs the block even then (2386).
    #[allow(clippy::too_many_arguments)]
    fn lock_wait(&mut self, items: &'a [LockItem], when: &'a Expr, taken: &[Rc<Held>], placed: &[bool], keys: &[usize], statics: bool, source: Option<&Option<Rc<RefCell<Cancel>>>>, at: Span, frame: &mut Frame) -> Res<bool> {
        let told = source.is_some();
        let source = source.and_then(Option::as_ref);
        loop {
            self.locking += 1;
            LOCKS.with(|locks| locks.set(locks.get() + 1));
        LOCKS.with(|locks| locks.set(locks.get() + 1));
            let holds = self.condition(when, frame);
            self.locking -= 1;
            LOCKS.with(|locks| locks.set(locks.get() - 1));
        LOCKS.with(|locks| locks.set(locks.get() - 1));
            if holds? {
                return Ok(false);
            }
            if source.is_some_and(|source| source.borrow().cancelled) || (told && self.cut_now()) {
                return Ok(true);
            }
            let held = match statics {
                true => Vec::new(),
                false => taken.iter().zip(placed).map(|(held, placed)| (held.clone(), 1 + usize::from(*placed))).collect(),
            };
            let wait = LockWait { fiber: self.me, keys: keys.to_vec(), held, told, cancellable: source.is_some() };
            if wait.alone() {
                return Err(Diag::panic(when.span, lonely_wait(&self.src[when.span.start..when.span.end], items, |item| &self.src[item.value.span.start..item.value.span.end]))
                    .hint(lonely_hint(&self.src[items[0].value.span.start..items[0].value.span.end], &items[0].name, &items[0].value.ty))
                    .into());
            }
            // What a task of `Task.run` that has not started yet does may end the wait: a change
            // of the value waits for the lock this fiber holds, but a cancel does not.
            self.start_lazy()?;
            if source.is_some_and(|source| source.borrow().cancelled) || (told && self.cut_now()) {
                return Ok(true);
            }
            self.io.sched.lock().lock_waits.push(wait);
            if let Some(source) = source {
                source.borrow_mut().waits.push(self.me);
            }
            let waited = self.io.sched.block(self.me, at);
            if let Some(source) = source {
                source.borrow_mut().waits.retain(|fiber| *fiber != self.me);
            }
            self.io.sched.lock().lock_waits.retain(|wait| wait.fiber != self.me);
            waited?;
        }
    }

    /// A `lock` block on the values whose cells are `keys` has ended: the fibers that wait in
    /// `lock ... when` on one of them look again.
    fn lock_ended(&self, keys: &[usize]) {
        let mut state = self.io.sched.lock();
        if state.lock_waits.is_empty() {
            return;
        }
        let (woken, waiting): (Vec<LockWait>, Vec<LockWait>) = std::mem::take(&mut state.lock_waits).into_iter().partition(|wait| wait.keys.iter().any(|key| keys.contains(key)));
        state.lock_waits = waiting;
        state.ready.extend(woken.iter().map(|wait| wait.fiber));
    }

    /// Where an atomic operation lets the other tasks run: the turn goes to the next fiber that
    /// is ready, the tasks of `Task.run` not started yet start, and this fiber is ready again
    /// after them. A fiber alone, or one inside a `lock` block, keeps the turn.
    fn pass_turn(&mut self) -> Res<()> {
        if self.locking > 0 {
            return Ok(());
        }
        self.hand_turn()
    }

    /// `pass_turn`, inside a `lock` block too: a fiber that waits for a static another finds.
    fn hand_turn(&mut self) -> Res<()> {
        {
            let state = self.io.sched.lock();
            let lazy = state.lazy.iter().any(|task| task.upgrade().is_some_and(|task| matches!(task.borrow().state, TaskState::Lazy(..))));
            if state.ready.is_empty() && state.outside.is_empty() && !lazy {
                return Ok(());
            }
        }
        self.start_lazy()?;
        let mut state = self.io.sched.lock();
        // Sockets and threads that are done by now make their fibers ready, without a wait.
        if !state.outside.is_empty() {
            Sched::wait_outside(&mut state, Some(Duration::ZERO));
        }
        let Some(next) = state.ready.pop_front() else { return Ok(()) };
        state.ready.push_back(self.me);
        self.io.sched.hand(state, self.me, next)
    }

    /// The tasks of `Task.run` that have not run start now, as they would on threads of their
    /// own in compiled code, and each runs until it waits.
    fn start_lazy(&mut self) -> Res<()> {
        loop {
            let lazy = std::mem::take(&mut self.io.sched.lock().lazy);
            if lazy.is_empty() {
                return Ok(());
            }
            for task in lazy.iter().filter_map(std::rc::Weak::upgrade) {
                if !matches!(task.borrow().state, TaskState::Lazy(..)) {
                    continue;
                }
                let TaskState::Lazy(name, args) = std::mem::replace(&mut task.borrow_mut().state, TaskState::Running) else { unreachable!("just seen") };
                let func = self.funcs[&*name];
                self.start_fiber(&task, func, None, args, true)?;
            }
        }
    }

    /// Before a call of C, which may wait as long as it likes: in compiled code it holds up
    /// only its own thread, so here the turn goes to the other fibers until it returns, as
    /// for a wait outside the run. A fiber alone in the run keeps the turn, and pays nothing.
    /// Gives what `c_back` takes the turn back with.
    fn c_leave(&mut self, at: Span) -> Res<Option<Leave>> {
        let alone = |state: &State, me: usize| me == 0 && state.fibers.is_empty() && state.lazy.iter().all(|task| task.upgrade().is_none_or(|task| !matches!(task.borrow().state, TaskState::Lazy(..))));
        if alone(&self.io.sched.lock(), self.me) {
            return Ok(None);
        }
        self.start_lazy()?;
        let (id, done) = self.work(at)?;
        let mut state = self.io.sched.lock();
        state.outside.insert(self.me, Outside::Work(id));
        state.thread = Some(Thread::take());
        match state.ready.pop_front() {
            Some(next) => Sched::give(&mut state, next),
            None => {
                // Nobody is ready: a thread of its own waits for the first that is, as the
                // fiber that gives the turn away does when it waits outside.
                state.running = NOBODY;
                drop(state);
                let sched = Baton(&self.io.sched as *const Sched);
                let driven = std::thread::Builder::new().spawn_scoped(self.scope, move || {
                    let sched = sched;
                    // SAFETY: the scheduler lives as long as the scope of the run's threads.
                    let sched = unsafe { &*sched.0 };
                    let mut state = sched.lock();
                    if state.running == NOBODY {
                        let next = Sched::next(&mut state, at);
                        Sched::give(&mut state, next);
                    }
                });
                if let Err(error) = driven {
                    return Err(Diag::panic(at, format!("the system refused a thread for the scheduler: {error}")).into());
                }
            }
        }
        Ok(Some(Leave { id, done }))
    }

    /// After a call of C that gave the turn away (`c_leave`): the scheduler is told the call
    /// is over, and the fiber waits for its turn.
    fn c_back(&mut self, left: Option<Leave>) -> Res<()> {
        let Some(Leave { id, done }) = left else { return Ok(()) };
        done.tell(id);
        let state = self.io.sched.lock();
        let mut state = self.io.sched.wait_turn(state, self.me);
        state.outside.remove(&self.me);
        Sched::resume(&mut state, self.me)
    }

    /// Fiber `me` waits outside the run for `what`, until it is ready or the token, if one is
    /// given, is cancelled. Gives whether the wait was cut short by a cancel.
    fn wait_for(&mut self, what: Outside, source: Option<&Rc<RefCell<Cancel>>>, at: Span) -> Res<bool> {
        if source.is_some_and(|source| source.borrow().cancelled) || self.cut_now() {
            return Ok(true);
        }
        // What the network waits for may be another task of this run.
        self.start_lazy()?;
        if source.is_some_and(|source| source.borrow().cancelled) || self.cut_now() {
            return Ok(true);
        }
        if let Some(source) = source {
            source.borrow_mut().waits.push(self.me);
        }
        self.io.sched.lock().outside.insert(self.me, what);
        let waited = self.io.sched.block(self.me, at);
        if let Some(source) = source {
            source.borrow_mut().waits.retain(|fiber| *fiber != self.me);
        }
        let cut = self.io.sched.lock().cut.remove(&self.me);
        waited?;
        Ok(cut)
    }

    /// An async read of an input that can make the program wait (the input of the program, or
    /// the end of a pipe of another program that `reader` reads): until what the read needs is
    /// in the block of the input, a thread reads into it and this fiber waits. A cancel ends the
    /// wait, and gives `Some(Error(Cancelled))`; what the thread reads stays in the block.
    /// `None` when the read can be done now.
    fn input_wait(&mut self, reader: &Rc<RefCell<Reader>>, call: StreamCall, args: &'a [Expr], token: Option<&'a Expr>, at: Span, frame: &mut Frame) -> Res<Option<Value>> {
        let need = match call {
            StreamCall::ReadLine | StreamCall::ReadLineBytes => crate::input::Need::Line,
            StreamCall::ReadText => crate::input::Need::End,
            StreamCall::ReadBytes => crate::input::Need::Bytes(cells_of(&owned(self.expr(&args[0], frame)?)).len()),
            StreamCall::ReadSome => crate::input::Need::Some,
            StreamCall::Fill => crate::input::Need::More(self.input_do(reader, |input| input.buffer().len())),
            _ => unreachable!("only reads wait for the input"),
        };
        let stdin = reader.borrow().is_stdin();
        let source = match token {
            Some(token) => self.token(token, frame)?,
            None => None,
        };
        loop {
            if source.as_ref().is_some_and(|source| source.borrow().cancelled) {
                return Ok(Some(failed(io_cancelled())));
            }
            if self.input_do(reader, |input| input.ready(need)) {
                return Ok(None);
            }
            if stdin && self.io.world.borrow().input_is_terminal {
                self.flush_out()?;
            }
            let (id, done) = self.work(at)?;
            let Some((id, work)) = self.input_do(reader, |input| input.fill(id)) else { continue };
            if let Some(work) = work {
                beside(at, "reading the input", move || {
                    work();
                    done.tell(id);
                })?;
            }
            if self.wait_for(Outside::Work(id), source.as_ref(), at)? {
                return Ok(Some(failed(io_cancelled())));
            }
        }
    }

    /// A number for a piece of work on a thread of its own, and what the thread tells the
    /// scheduler through when it has ended.
    fn work(&mut self, at: Span) -> Res<(u64, std::sync::Arc<crate::net::Done>)> {
        let mut state = self.io.sched.lock();
        if state.wake.is_none() {
            let wake = crate::net::Wake::new().map_err(|error| Diag::panic(at, format!("the system refused a socket for the scheduler: {error}")))?;
            state.wake = Some(wake);
        }
        state.works += 1;
        let done = state.wake.as_ref().expect("made above").done.clone();
        Ok((state.works, done))
    }

    /// The functions of the network. A socket that is not ready gives the turn away until it
    /// is; a token is looked at before the work, and a wait it cuts short leaves the socket as
    /// it was, so nothing that came is lost.
    fn net(&mut self, call: NetCall, recv: &'a Expr, args: &'a [Expr], token: Option<&'a Expr>, at: Span, frame: &mut Frame) -> Res<Value> {
        let io_failed = |error: std::io::Error| failed(io_cause(Some(&error), error.raw_os_error()));
        match call {
            NetCall::Bind => {
                let Value::Str(address) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker makes the address text") };
                Ok(match crate::net::bind_address(&address) {
                    None => failed(io_host_not_found()),
                    Some(address) => match crate::net::bind(address) {
                        Ok(listener) => ok(Value::Listener(Rc::new(listener))),
                        Err(error) => io_failed(error),
                    },
                })
            }
            NetCall::UnixBind | NetCall::UnixConnect => {
                let Value::Str(path) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker makes the path text") };
                if let Some(token) = token {
                    if self.token(token, frame)?.as_ref().is_some_and(|source| source.borrow().cancelled) {
                        return Ok(failed(io_cancelled()));
                    }
                }
                let made = match call {
                    NetCall::UnixBind => crate::net::UnixListening::bind(&path).map(|listener| Value::UnixListener(Rc::new(listener))),
                    _ => crate::net::unix_connect(&path).map(|stream| Value::Socket(Rc::new(stream))),
                };
                Ok(match made {
                    Ok(value) => ok(value),
                    Err(Ok(crate::net::UnixPath::NotFound)) => failed(io_cause(None, Some(crate::sys::NOT_FOUND))),
                    Err(Ok(crate::net::UnixPath::TooLong)) => failed(io_too_long()),
                    Err(Err(error)) => io_failed(error),
                })
            }
            NetCall::Connect => {
                let Value::Str(address) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker makes the address text") };
                let address = address.to_string();
                let source = match token {
                    Some(token) => self.token(token, frame)?,
                    None => None,
                };
                if source.as_ref().is_some_and(|source| source.borrow().cancelled) {
                    return Ok(failed(io_cancelled()));
                }
                let (id, done) = self.work(at)?;
                let slot = std::sync::Arc::new(Mutex::new(None));
                let kept = slot.clone();
                beside(at, "connecting", move || {
                    let connected = crate::net::connect(&address);
                    *kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(connected);
                    done.tell(id);
                })?;
                if self.wait_for(Outside::Work(id), source.as_ref(), at)? {
                    return Ok(failed(io_cancelled()));
                }
                let connected = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take().expect("the work has ended");
                Ok(match connected {
                    Ok(stream) => ok(Value::Socket(Rc::new(stream))),
                    Err(None) => failed(io_host_not_found()),
                    Err(Some(error)) => io_failed(error),
                })
            }
            NetCall::Reader => {
                let Value::Socket(stream) = owned(self.expr(recv, frame)?) else { unreachable!("the checker calls `reader` on a stream") };
                let limit = match args.first() {
                    Some(arg) => match strip(self.expr(arg, frame)?) {
                        Value::Int(_, limit) if limit < 1 => {
                            return Err(Diag::panic(arg.span, format!("the longest line of a reader is at least 1 byte, and this is {limit}")).into())
                        }
                        Value::Int(_, limit) => usize::try_from(limit).unwrap_or(usize::MAX),
                        _ => unreachable!("the checker makes the limit a number"),
                    },
                    None => READER_LIMIT,
                };
                let net = NetReader { stream, block: Vec::new(), at: 0, ended: false, limit, too_long: false };
                Ok(Value::Reader(Rc::new(RefCell::new(Reader { file: None, net: Some(net), pipe: None, done: 0, seekable: false }))))
            }
            NetCall::Port => {
                let Value::Listener(listener) = owned(self.expr(recv, frame)?) else { unreachable!("the checker calls `port` on a listener") };
                Ok(Value::Int(IntTy::Int, listener.local_addr().map_or(0, |address| address.port()) as i128))
            }
            NetCall::Accept => {
                let (listener, unix) = match owned(self.expr(recv, frame)?) {
                    Value::Listener(listener) => (Some(listener), None),
                    Value::UnixListener(listener) => (None, Some(listener)),
                    _ => unreachable!("the checker calls `accept` on a listener"),
                };
                let source = match token {
                    Some(token) => self.token(token, frame)?,
                    None => None,
                };
                let fd = match (&listener, &unix) {
                    (Some(listener), _) => crate::net::fd_of(&**listener),
                    (_, Some(unix)) => unix.fd(),
                    _ => unreachable!("one of the two"),
                };
                if source.as_ref().is_some_and(|source| source.borrow().cancelled) {
                    return Ok(failed(io_cancelled()));
                }
                loop {
                    let taken = match (&listener, &unix) {
                        // A connection of TCP sends a small piece at once (`TCP_NODELAY`, 1966).
                        (Some(listener), _) => listener.accept().map(|(stream, _)| {
                            let _ = stream.set_nodelay(true);
                            stream
                        }),
                        (_, Some(unix)) => unix.accept(),
                        _ => unreachable!("one of the two"),
                    };
                    match taken {
                        Ok(stream) => {
                            return Ok(match stream.set_nonblocking(true) {
                                Ok(()) => ok(Value::Socket(Rc::new(stream))),
                                Err(error) => io_failed(error),
                            });
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            if self.wait_for(Outside::Socket(fd, false), source.as_ref(), at)? {
                                return Ok(failed(io_cancelled()));
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(error) => return Ok(io_failed(error)),
                    }
                }
            }
            NetCall::Receive => {
                let Value::Socket(stream) = owned(self.expr(recv, frame)?) else { unreachable!("the checker calls `receive` on a stream") };
                let cells = cells_of(&owned(self.expr(&args[0], frame)?));
                let source = match token {
                    Some(token) => self.token(token, frame)?,
                    None => None,
                };
                let fd = crate::net::fd_of(&*stream);
                let mut bytes = vec![0u8; cells.len()];
                if source.as_ref().is_some_and(|source| source.borrow().cancelled) {
                    return Ok(failed(io_cancelled()));
                }
                loop {
                    match (&*stream).read(&mut bytes) {
                        Ok(got) => {
                            cells.put_bytes(&bytes[..got]);
                            return Ok(ok(Value::Int(IntTy::Nint, got as i128)));
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            if self.wait_for(Outside::Socket(fd, false), source.as_ref(), at)? {
                                return Ok(failed(io_cancelled()));
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(error) => return Ok(io_failed(error)),
                    }
                }
            }
            NetCall::Send | NetCall::SendPieces => {
                let Value::Socket(stream) = owned(self.expr(recv, frame)?) else { unreachable!("the checker calls `send` on a stream") };
                // The pieces go out as one run of bytes, as `writev` sends them.
                let bytes = match call {
                    NetCall::Send => byte_values(&owned(self.expr(&args[0], frame)?)),
                    _ => cells_of(&owned(self.expr(&args[0], frame)?)).cells().iter().flat_map(|piece| byte_values(&owned(piece.borrow().clone()))).collect(),
                };
                let source = match token {
                    Some(token) => self.token(token, frame)?,
                    None => None,
                };
                let fd = crate::net::fd_of(&*stream);
                if source.as_ref().is_some_and(|source| source.borrow().cancelled) {
                    return Ok(failed(io_cancelled()));
                }
                // A cancel cuts a wait short; what went out before it has gone out.
                let mut sent = 0;
                while sent < bytes.len() {
                    match (&*stream).write(&bytes[sent..]) {
                        Ok(n) => sent += n,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            if self.wait_for(Outside::Socket(fd, true), source.as_ref(), at)? {
                                return Ok(failed(io_cancelled()));
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(error) => return Ok(io_failed(error)),
                    }
                }
                Ok(ok(Value::Void))
            }
        }
    }

    /// Runs `func(args)` for `task` on a fiber of its own, which gets the turn now. With
    /// `caller_ready` this fiber is next once the new one waits; otherwise this one waits for
    /// the task and goes on when it ends.
    fn start_fiber(&mut self, task: &Rc<RefCell<Task>>, func: &'a Func, this: Option<Value>, args: Vec<Value>, caller_ready: bool) -> Res<usize> {
        let started = task.borrow().started;
        let id = {
            let mut state = self.io.sched.lock();
            let id = state.next_fiber;
            state.next_fiber += 1;
            state.fibers.insert(id);
            state.wakers.insert(id, std::sync::Arc::new(Condvar::new()));
            id
        };
        let mut inner = Interp {
            funcs: self.funcs.clone(),
            methods: self.methods.clone(),
            structs: self.structs.clone(),
            enums: self.enums.clone(),
            src: self.src,
            io: self.io,
            scope: self.scope,
            me: id,
            in_test: self.in_test,
            guards: Vec::new(),
            aliases: self.aliases.clone(),
            started: Vec::new(),
            plain: self.plain,
            hints: self.hints,
            foreign: self.foreign,
            libraries: self.libraries,
            errno: [0; 2],
            locking: 0,
            atomics: 0,
            consts: self.consts,
            windows: self.windows,
            capture: std::ptr::null(),
            captured: None,
            grouping: None,
            yields: Vec::new(),
            iter_call: None,
            iter_run: false,
        };
        let weak = Rc::downgrade(task);
        let name: Rc<str> = func.name.as_str().into();
        let io = self.io;
        let work = Baton(move || {
            let sched = &io.sched;
            let state = sched.lock();
            let mut state = sched.wait_turn(state, id);
            let begun = Sched::resume(&mut state, id);
            drop(state);
            FIBER_TASK.with(|task| *task.borrow_mut() = Some((weak.clone(), started, name.clone())));
            let mut panicked = false;
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let result = begun.and_then(|()| inner.call(func, this, args, started));
                // A panic under a group ends this task alone (2628): told, if it was not, and the
                // task ends as panicked.
                if matches!(&result, Err(Unwind::Stop(stop)) if matches!(&**stop, Stop::Panicked | Stop::Diag(_))) && unwinding_alone() {
                    inner.tell_untold();
                    UNWINDING.with(|unwinding| unwinding.set(false));
                    panicked = true;
                }
                drop(inner);
                // A panic that already shows a second place keeps it: the line of a task
                // started inside this one, or the borrow it met.
                result.map_err(|unwind| match unwind {
                    Unwind::Stop(stop) if matches!(&*stop, Stop::Diag(diag) if diag.kind == crate::diag::Kind::Panic && diag.related.is_none()) => {
                        let Stop::Diag(diag) = *stop else { unreachable!() };
                        Unwind::Stop(Box::new(Stop::Diag(diag.related(started, format!("in the task `{}` started here", short_name(&name))))))
                    }
                    other => other,
                })
            }));
            // The look at the task is let go here, while this fiber has the turn: once the turn
            // goes on, the fiber that awaits the task may let the task itself go, and the counts
            // of an `Rc` are not counted across threads.
            let task = weak.upgrade();
            drop(weak);
            match ran {
                Ok(_) if panicked => sched.finish_panicked(id, task, started),
                Ok(result) => sched.finish(id, task, result, started),
                Err(crash) => {
                    drop(task);
                    let mut state = sched.lock();
                    state.fibers.remove(&id);
                    state.wakers.remove(&id);
                    state.crashed = Some(crash);
                    state.thread = Some(Thread::take());
                    Sched::give(&mut state, 0);
                }
            }
        });
        let spawned = std::thread::Builder::new().stack_size(crate::STACK_BYTES).spawn_scoped(self.scope, move || {
            mark_stack(crate::STACK_BYTES);
            let work = work;
            (work.0)()
        });
        if let Err(error) = spawned {
            let mut state = self.io.sched.lock();
            state.fibers.remove(&id);
            state.wakers.remove(&id);
            drop(state);
            return Err(Diag::panic(started, format!("the system refused a thread for this task: {error}")).into());
        }
        let mut state = self.io.sched.lock();
        if caller_ready {
            state.ready.push_front(self.me);
        }
        self.io.sched.hand(state, self.me, id)?;
        Ok(id)
    }

    /// After a stop on fiber 0: every other fiber still waiting gets the turn once, one after
    /// the other, and unwinds.
    fn end_fibers(&mut self) {
        let sched = &self.io.sched;
        let mut state = sched.lock();
        state.ending = true;
        state.ready.clear();
        state.timers.clear();
        state.outside.clear();
        while let Some(&fiber) = state.fibers.iter().next() {
            state.thread = Some(Thread::take());
            Sched::give(&mut state, fiber);
            state = sched.wait_turn(state, 0);
            if let Some(thread) = state.thread.take() {
                thread.put();
            }
        }
        state.ending = false;
        state.stop = None;
    }

    fn call(&mut self, func: &'a Func, this: Option<Value>, args: Vec<Value>, call_span: Span) -> Res<Value> {
        // An iterator function runs when the loop that goes over it is ready: the head of a
        // `for` only finds what it is given (choice 2866).
        if func.yields && !std::mem::take(&mut self.iter_run) {
            self.iter_call = Some((func, this, args, call_span));
            return Ok(Value::Void);
        }
        // As deep as the stack of the thread holds (choice 1823), as in compiled code; the
        // panic says the same and adds the call.
        if stack_spent() {
            return Err(Diag::panic(call_span, "stack overflow: calls are nested deeper than the stack of this thread holds")
                .note(format!("last called: `{}`", func.name))
                .into());
        }
        let mut frame = Frame { scopes: vec![Scope::default()], windows: Vec::new(), temps: Vec::new() };
        if let Some(this) = this {
            frame.declare("this", this);
        }
        for (param, value) in func.params.iter().zip(args) {
            frame.declare(&param.name, value);
        }
        let result = self.block(&func.body, &mut frame);
        // What the function still holds ends in the reverse order of its names. A stop of the
        // run waits for nothing: the program ends. Otherwise a task left behind (an exit with
        // an error) is awaited where its name ends, before what was declared before it.
        // A panic that ends a task under a group alone is not a stop: what the function holds is
        // let go, disposed of and waited for as it unwinds (choices 2625, 2626).
        let stops = matches!(result, Err(Unwind::Stop(_) | Unwind::Abandon)) && !unwinding_alone();
        // Such a panic is told before anything runs, so it is moved to the call of the program now,
        // as it will be below.
        if matches!(&result, Err(Unwind::Stop(stop)) if matches!(&**stop, Stop::Diag(diag) if diag.kind == crate::diag::Kind::Panic && in_library(self.libraries, diag.span.start)))
            && !in_library(self.libraries, call_span.start)
            && !(func.this.is_some() && crate::emit_c::RUNTIME_METHODS.contains(&func.name.as_str()))
        {
            UNTOLD.with(|untold| {
                if let Some(diag) = untold.borrow_mut().as_mut() {
                    diag.span = call_span;
                    diag.hint = None;
                }
            });
        }
        let mut ended = Ok(());
        while let Some(mut scope) = frame.scopes.pop() {
            while let Some(slot) = scope.pop() {
                let_go_cell(slot);
                if ended.is_ok() && !stops && !self.started.is_empty() {
                    ended = self.unwaited();
                }
            }
        }
        ended?;
        if !self.started.is_empty() && !stops {
            self.unwaited()?;
        }
        if !stops {
            self.disposals()?;
        }
        match result {
            Ok(Flow::Return(value)) | Err(Unwind::Return(value)) => Ok(value),
            Ok(_) => Ok(Value::Void),
            // A panic inside the language's own module or a package is shown at the call of the
            // program that led there, as `#[track_caller]` does in Rust: the line in the library
            // says nothing to the one who called it (choice 2285).
            Err(Unwind::Stop(mut stop))
                if matches!(&*stop, Stop::Diag(diag) if diag.kind == crate::diag::Kind::Panic && in_library(self.libraries, diag.span.start))
                    && !in_library(self.libraries, call_span.start)
                    && !(func.this.is_some() && crate::emit_c::RUNTIME_METHODS.contains(&func.name.as_str())) =>
            {
                // A hint there would name code the caller cannot see.
                let Stop::Diag(diag) = &mut *stop else { unreachable!() };
                diag.span = call_span;
                diag.hint = None;
                Err(Unwind::Stop(stop))
            }
            Err(other) => Err(other),
        }
    }

    fn block(&mut self, block: &'a Block, frame: &mut Frame) -> Res<Flow> {
        frame.scopes.push(Scope::default());
        let mut flow = Flow::Next;
        for stmt in block {
            flow = self.stmt(stmt, frame)?;
            if !matches!(flow, Flow::Next) {
                break;
            }
        }
        frame.scopes.pop();
        self.disposals()?;
        Ok(flow)
    }

    /// A statement. What it lent of `shared checked` values ends with it.
    fn stmt(&mut self, stmt: &'a Stmt, frame: &mut Frame) -> Res<Flow> {
        // What the test of an `if` or a `while` made and let go ends before the block runs.
        self.disposals()?;
        let mark = self.guards.len();
        let temps = frame.temps.len();
        let flow = self.stmt_in(stmt, frame);
        self.guards.truncate(mark);
        // What the statement made with no name ends with it, newest first (2348, 2351); on a
        // way out (`return`, `try`) before the names of the function.
        end_temps(frame, temps);
        if flow.is_ok() {
            self.disposals()?;
        }
        flow
    }

    /// The values with no name made since `mark` end here, newest first, and what they hold
    /// of `IDisposable` types is disposed of now: after the test of an `if` or a `while`, the
    /// collection of a `for`, and a part that runs only sometimes (choice 2349).
    fn settle(&mut self, frame: &mut Frame, mark: usize) -> Res<()> {
        if frame.temps.len() == mark {
            return Ok(());
        }
        end_temps(frame, mark);
        self.disposals()
    }

    /// Runs `dispose` on the values of `IDisposable` types that their last owner let go, in
    /// the order it did. What one of them holds ends after its `dispose`, before the next
    /// value: the order of compiled code, which drops a value field by field.
    fn disposals(&mut self) -> Res<()> {
        if PENDING.with(|pending| pending.borrow().is_empty()) {
            return Ok(());
        }
        loop {
            let batch = PENDING.with(|pending| std::mem::take(&mut *pending.borrow_mut()));
            if batch.is_empty() {
                return Ok(());
            }
            self.tell_untold();
            for (name, cells) in batch {
                let func = self.methods[&*name]["dispose"];
                let value = cell(Value::Struct(name, Fields::plain(cells)));
                self.call(func, Some(Value::Borrow(value.clone())), Vec::new(), func.name_span)?;
                drop(value);
                self.disposals()?;
            }
        }
    }

    fn stmt_in(&mut self, stmt: &'a Stmt, frame: &mut Frame) -> Res<Flow> {
        match &stmt.kind {
            // A `$"..."` kept in a variable: what it names is looked at here, and it is
            // written where the variable is used (choice 2343).
            StmtKind::Let { name, init: init @ Expr { kind: ExprKind::Interp(parts), .. }, .. } if init.ty == Ty::Fmt => {
                let line = self.interp_pieces(parts, frame)?;
                frame.declare(name, Value::FmtKept(Rc::new(line)));
            }
            StmtKind::Let { name, init: init @ Expr { kind: ExprKind::Var(from), .. }, .. } if init.ty == Ty::Fmt => {
                let value = fresh(&frame.slot(from).borrow());
                frame.declare(name, value);
            }
            StmtKind::Let { name, init, .. } => {
                let value = self.expr(init, frame)?;
                frame.declare(name, value);
            }
            // A write into raw memory: the right side first, as for any place.
            StmtKind::Assign { target, .. } if target.in_raw_memory() => return self.stmt_assign_raw(stmt, frame),
            // `u.word = 3`: the bytes of the field are written over those of the union.
            StmtKind::Assign { target: Expr { kind: ExprKind::Field { recv, .. }, .. }, .. } if self.union_of(recv).is_some() => return self.stmt_assign_union(stmt, frame),
            StmtKind::Assign { .. } => return self.stmt_assign(stmt, frame),
            StmtKind::If { .. } => return self.stmt_if(stmt, frame),
            StmtKind::While { .. } => return self.stmt_while(stmt, frame),
            StmtKind::For { .. } => return self.stmt_for(stmt, frame),
            StmtKind::ForEach { .. } => return self.stmt_for_each(stmt, frame),
            // `read folder as f { ... }`: what the `shared` value holds, lent for the block.
            StmtKind::As { value, name, body, .. } => {
                let holder = self.expr(value, frame)?;
                let Some(held) = held_of(&holder) else { unreachable!("the checker opens only a `shared` value") };
                frame.scopes.push(Scope::default());
                frame.declare(name, Value::Borrow(held.value.clone()));
                let flow = self.block(body, frame);
                frame.scopes.pop();
                return flow;
            }
            // `lock a as x, b as y { ... }`: what each `shared locked` value holds, lent to
            // change for the block. Tasks change hands only where one waits, and nothing in
            // the block waits, so no other task holds the lock here.
            StmtKind::Unsafe(body) => return self.block(body, frame),
            // A const of a block: its value was found when the program was compiled.
            StmtKind::Const { .. } | StmtKind::Static { .. } => {}
            StmtKind::Lock { .. } => return self.stmt_lock(stmt, frame),
            StmtKind::Return(value) => {
                let value = match value {
                    Some(expr) => self.expr(expr, frame)?,
                    None => Value::Void,
                };
                return Ok(Flow::Return(value));
            }
            StmtKind::Break(label) => return Ok(Flow::Break(label.as_ref().map(|label| label.name.clone()))),
            StmtKind::Continue(label) => return Ok(Flow::Continue(label.as_ref().map(|label| label.name.clone()))),
            StmtKind::Yield(value) => return self.stmt_yield(value, frame),
            StmtKind::Expr(expr) | StmtKind::Discard(expr) => {
                self.expr(expr, frame)?;
            }
        }
        Ok(Flow::Next)
    }

    #[inline(never)]
    fn stmt_assign_raw(&mut self, stmt: &'a Stmt, frame: &mut Frame) -> Res<Flow> {
        let StmtKind::Assign { target, op, value, .. } = &stmt.kind else { unreachable!() };
        let mut new = strip(self.expr(value, frame)?);
        let verb = if op.is_some() { "read" } else { "written" };
        let spot = self.raw_place(target, verb, frame)?;
        if let Some(op) = op {
            let old = spot.read(self.plain, target.span)?;
            new = binary(*op, old, new, stmt.span).map_err(|diag| self.hinted(diag))?;
        }
        if let Some((_, width)) = spot.bits {
            fits_bits(&new, width, stmt.span)?;
        }
        spot.write(&new, self.plain);
        windows_in(self.plain, stmt.span)?;
        Ok(Flow::Next)
    }

    #[inline(never)]
    fn stmt_assign_union(&mut self, stmt: &'a Stmt, frame: &mut Frame) -> Res<Flow> {
        let StmtKind::Assign { target: place @ Expr { kind: ExprKind::Field { recv, index, .. }, .. }, value, .. } = &stmt.kind else { unreachable!() };
        let name = self.union_of(recv).expect("matched above");
        let new = self.expr(value, frame)?;
        let ty = self.plain[&name].fields[*index].clone();
        let mut holder = self.place(recv, frame)?;
        loop {
            let found = holder.borrow().clone();
            match found {
                Value::Ptr(inner) | Value::Borrow(inner) => holder = inner,
                Value::Shared(held) => holder = held.value.clone(),
                Value::Struct(_, fields) => {
                    let mut bytes = union_bytes(&fields);
                    remember_pointer(&new);
                    let given = bytes_of(&new, &ty, self.plain);
                    bytes[..given.len()].copy_from_slice(&given);
                    *holder.borrow_mut() = union_value(&name, &bytes);
                    break;
                }
                _ => unreachable!("the checker found a union at {}", place.span.start),
            }
        }
        Ok(Flow::Next)
    }

    #[inline(never)]
    fn stmt_assign(&mut self, stmt: &'a Stmt, frame: &mut Frame) -> Res<Flow> {
        let StmtKind::Assign { target, op, value, through } = &stmt.kind else { unreachable!() };
        let mut new = self.expr(value, frame)?;
        // An item kept as bytes is written where it lies.
        if matches!(target.kind, ExprKind::Index { .. }) {
            let slot = match self.item_spot(target, frame)? {
                Spot::Item(items, at) => {
                    if let Some(op) = op {
                        let old = items.get(at).expect("an item in range");
                        new = binary(*op, old, new, stmt.span).map_err(|diag| self.hinted(diag))?;
                    }
                    items.set(at, strip(new));
                    return Ok(Flow::Next);
                }
                Spot::Cell(slot) => slot,
            };
            let slot = if *through { behind_borrows(slot) } else { slot };
            if let Some(op) = op {
                let old = strip(slot.borrow().clone());
                new = binary(*op, old, new, stmt.span).map_err(|diag| self.hinted(diag))?;
            }
            let old = std::mem::replace(&mut *slot.borrow_mut(), new);
            let_go(old);
            return Ok(Flow::Next);
        }
        let width = match &target.kind {
            ExprKind::Field { recv, index, .. } => struct_name(&recv.ty).and_then(|name| self.plain.get(name)).and_then(|plain| plain.bits[*index]),
            _ => None,
        };
        let mut target = self.place(target, frame)?;
        if *through {
            target = behind_borrows(target);
        }
        if let Some(op) = op {
            let old = strip(target.borrow().clone());
            new = binary(*op, old, new, stmt.span).map_err(|diag| self.hinted(diag))?;
        }
        if let Some(width) = width {
            fits_bits(&new, width, stmt.span)?;
        }
        let old = std::mem::replace(&mut *target.borrow_mut(), new);
        let_go(old);
        Ok(Flow::Next)
    }

    #[inline(never)]
    fn stmt_if(&mut self, stmt: &'a Stmt, frame: &mut Frame) -> Res<Flow> {
        let StmtKind::If { cond, then, els, after } = &stmt.kind else { unreachable!() };
        // The scope holds the names of an `is` pattern in the condition.
        frame.scopes.push(Scope::default());
        let temps = frame.temps.len();
        let test = self.condition(cond, frame)?;
        self.settle(frame, temps)?;
        let flow = if test {
            self.block(then, frame)?
        } else if let Some(els) = els {
            self.block(els, frame)?
        } else {
            Flow::Next
        };
        let names = frame.scopes.pop().expect("the scope of the condition");
        // `if r is not Ok(value) { return }`: the code after it sees `value`.
        keep_names(after, names, frame);
        Ok(flow)
    }

    #[inline(never)]
    fn stmt_while(&mut self, stmt: &'a Stmt, frame: &mut Frame) -> Res<Flow> {
        let StmtKind::While { cond, body, after, label } = &stmt.kind else { unreachable!() };
        let depth = frame.scopes.len();
        let mark = self.guards.len();
        loop {
            // What the condition lent for the names it gave ends with the round.
            self.guards.truncate(mark);
            frame.scopes.push(Scope::default());
            let temps = frame.temps.len();
            let test = self.condition(cond, frame)?;
            self.settle(frame, temps)?;
            let flow = match test {
                true => loop_flow(self.block(body, frame))?,
                false => {
                    // `while r is not Ok(value) { ... }`: the code after it sees `value`.
                    let names = frame.scopes.pop().expect("the scope of the condition");
                    keep_names(after, names, frame);
                    Flow::Break(None)
                }
            };
            frame.scopes.truncate(depth);
            match round(flow, label.as_ref()) {
                Round::Next => {}
                Round::Stop => break,
                Round::Leave(flow) => return Ok(flow),
            }
        }
        Ok(Flow::Next)
    }

    #[inline(never)]
    fn stmt_for(&mut self, stmt: &'a Stmt, frame: &mut Frame) -> Res<Flow> {
        let StmtKind::For { var, from, to, body, reversed, label, .. } = &stmt.kind else { unreachable!() };
        let temps = frame.temps.len();
        let (Value::Int(ty, start), Value::Int(_, end)) = (self.expr(from, frame)?, self.expr(to, frame)?) else {
            unreachable!("the checker makes range bounds integers")
        };
        self.settle(frame, temps)?;
        let depth = frame.scopes.len();
        let rounds: Box<dyn Iterator<Item = _>> = if *reversed { Box::new((start..end).rev()) } else { Box::new(start..end) };
        // One scope holds the name of every round, its cell kept from round to round.
        frame.scopes.push(Scope::default());
        for i in rounds {
            frame.scopes[depth].start_round(var, Value::Int(ty, i));
            let flow = loop_flow(self.block(body, frame))?;
            frame.scopes.truncate(depth + 1);
            frame.scopes[depth].end_round();
            match round(flow, label.as_ref()) {
                Round::Next => {}
                Round::Stop => break,
                Round::Leave(flow) => {
                    frame.scopes.truncate(depth);
                    return Ok(flow);
                }
            }
        }
        frame.scopes.truncate(depth);
        Ok(Flow::Next)
    }

    #[inline(never)]
    /// A `for` over an iterator function (choices 2865-2888). The function runs, and each
    /// `yield` of it runs a round of the body in the frame of this function, which is kept
    /// with the loop meanwhile. A loop that only gives each item on is not a loop of its own:
    /// the function it goes over gives to the loop this one gives to, however deep the
    /// functions go over one another (choice 2879).
    fn stmt_for_iterator(&mut self, stmt: &'a Stmt, passes: bool, frame: &mut Frame) -> Res<Flow> {
        let StmtKind::ForEach { var, iter, body, label, .. } = &stmt.kind else { unreachable!() };
        self.expr(iter, frame)?;
        let (func, this, args, span) = self.iter_call.take().expect("the checker finds the call of an iterator function at the head of this loop");
        if passes {
            self.iter_run = true;
            self.call(func, this, args, span)?;
            // The loop this function gives to was left: the function ends here too.
            return Ok(match self.yields.last() {
                Some(target) if target.left.is_some() => Flow::Return(Value::Void),
                _ => Flow::Next,
            });
        }
        let depth = frame.scopes.len();
        // One scope holds the name of every round, its cell kept from round to round.
        frame.scopes.push(Scope::default());
        let caller = std::mem::replace(frame, Frame { scopes: Vec::new(), windows: Vec::new(), temps: Vec::new() });
        self.yields.push(Over { frame: caller, var, body, depth, left: None });
        self.iter_run = true;
        let ended = self.call(func, this, args, span);
        let target = self.yields.pop().expect("pushed above");
        *frame = target.frame;
        frame.scopes.truncate(depth);
        ended?;
        match target.left {
            None => Ok(Flow::Next),
            Some(flow) => Ok(match round(flow?, label.as_ref()) {
                Round::Next | Round::Stop => Flow::Next,
                Round::Leave(flow) => flow,
            }),
        }
    }

    /// `yield value`: a round of the loop that goes over this function, with the value. When
    /// the body leaves the loop, the function ends here as at a `return`.
    #[inline(never)]
    fn stmt_yield(&mut self, value: &'a Expr, frame: &mut Frame) -> Res<Flow> {
        let item = self.expr(value, frame)?;
        let mut target = self.yields.pop().expect("an iterator function runs for a loop");
        let depth = target.depth;
        target.frame.scopes[depth].start_round(target.var, item);
        let flow = loop_flow(self.block(target.body, &mut target.frame));
        target.frame.scopes.truncate(depth + 1);
        target.frame.scopes[depth].end_round();
        let left = match flow {
            Ok(Flow::Next | Flow::Continue(None)) => None,
            // A `try` in the body leaves the function the loop is in.
            Err(Unwind::Return(value)) => Some(Err(Unwind::Return(value))),
            Err(stop) => {
                self.yields.push(target);
                return Err(stop);
            }
            Ok(flow) => Some(Ok(flow)),
        };
        let leaves = left.is_some();
        target.left = left;
        self.yields.push(target);
        Ok(if leaves { Flow::Return(Value::Void) } else { Flow::Next })
    }

    #[inline(never)]
    fn stmt_for_each(&mut self, stmt: &'a Stmt, frame: &mut Frame) -> Res<Flow> {
        let StmtKind::ForEach { var, iter, body, by, label, over, .. } = &stmt.kind else { unreachable!() };
        if let Some(over) = over {
            return self.stmt_for_iterator(stmt, over.passes, frame);
        }
        // A const is gone over where it is, each item copied as it comes: an array of
        // 64 MB of `embed` is not copied whole first (#45).
        let constant = matches!(iter.kind, ExprKind::Const(_));
        let temps = frame.temps.len();
        let collection = match constant {
            true => owned(self.place(iter, frame)?.borrow().clone()),
            false => owned(self.expr(iter, frame)?),
        };
        self.settle(frame, temps)?;
        // A loop handed the collection owns its items one by one: each ends with its
        // turn, as in compiled code, and not with the collection.
        let owns = by.is_none() && !constant && (iter.moved || !iter.is_place());
        // A map or a set is gone over as it was when the loop started.
        let entry = |(key, value): &(Value, Cell)| {
            let value = if owns { cell(value.replace(Value::Null)) } else { value.clone() };
            cell(Value::Struct("entry".into(), Fields::plain(vec![cell(key.clone()), value])))
        };
        let snapshot: Option<Vec<Cell>> = match &collection {
            Value::Map(entries) => Some(entries.borrow().values().map(entry).collect()),
            Value::Set(items) => Some(items.borrow().values().cloned().map(cell).collect()),
            // A set of flags: each flag of one bit it has, in the order the enum writes them
            // (choice 2782).
            Value::Enum(owner, bits, none) if self.enums.get(&**owner).is_some_and(|decl| decl.flags.is_some()) => {
                let (owner, bits, none) = (owner.clone(), *bits, none.clone());
                let numbers = self.flag_numbers(&owner, iter.span)?;
                Some(numbers.into_iter().filter(|number| number.is_power_of_two() && bits & number != 0).map(|number| cell(Value::Enum(owner.clone(), number, none.clone()))).collect())
            }
            _ => None,
        };
        let depth = frame.scopes.len();
        // One scope holds the name of every round, its cell kept from round to round.
        frame.scopes.push(Scope::default());
        let mut next = 0;
        loop {
            let item = match (&collection, &snapshot) {
                (_, Some(items)) => items.get(next).cloned(),
                (Value::Iter(cursor), _) => cursor.borrow_mut().next().map(cell),
                (Value::Lines(lines), _) => self.next_line(lines, iter.span)?.map(cell),
                (Value::Chan(end), _) => match self.receive(&end.chan, None, false, iter.span)? {
                    Ok(Value::Null) => None,
                    Ok(item) => Some(cell(item)),
                    Err(_) => unreachable!("no token is given"),
                },
                // An item kept as bytes is given to the loop in a cell of its own, also to read; an
                // item lent to change is in the store, which is made cells (choice 2660).
                (Value::List(items) | Value::Array(items) | Value::Slice(items), _) if items.is_bytes() && by != &Some(Mode::Ref) => items.get(next).map(cell),
                (Value::List(items) | Value::Array(items) | Value::Slice(items), _) => items.cells().get(next).cloned(),
                (Value::Bytes(text, start, end), _) => text.as_bytes()[*start..*end].get(next).copied().map(byte_cell),
                _ => unreachable!("the checker only lets `for` go over a collection"),
            };
            let Some(item) = item else { break };
            next += 1;
            let bound = match (by, owns) {
                (Some(_), _) => Value::Borrow(item),
                (None, true) => item.replace(Value::Null),
                (None, false) if matches!(collection, Value::Chan(_)) => item.replace(Value::Null),
                (None, false) if constant => fresh(&item.borrow()),
                (None, false) => item.borrow().clone(),
            };
            frame.scopes[depth].start_round(var, bound);
            let flow = loop_flow(self.block(body, frame))?;
            frame.scopes.truncate(depth + 1);
            frame.scopes[depth].end_round();
            match round(flow, label.as_ref()) {
                Round::Next => {}
                Round::Stop => break,
                Round::Leave(flow) => {
                    frame.scopes.truncate(depth);
                    return Ok(flow);
                }
            }
        }
        frame.scopes.truncate(depth);
        Ok(Flow::Next)
    }

    #[inline(never)]
    fn stmt_lock(&mut self, stmt: &'a Stmt, frame: &mut Frame) -> Res<Flow> {
        let StmtKind::Lock { items, when, body, token, cancelled, .. } = &stmt.kind else { unreachable!() };
        // The token is lent before the locks are taken.
        let source = match token {
            Some(token) => Some(self.token(token, frame)?),
            None => None,
        };
        let mut taken: Vec<Rc<Held>> = Vec::new();
        let mut keys: Vec<usize> = Vec::new();
        let mut placed: Vec<bool> = Vec::new();
        frame.scopes.push(Scope::default());
        let mut statics: Vec<(&str, usize)> = Vec::new();
        for (position, item) in items.iter().enumerate() {
            // `lock Settings as s`: a `static locked` value, in its cell.
            if let ExprKind::Static(name) = &item.value.kind {
                if let Some(&(_, first)) = statics.iter().find(|(other, _)| *other == name) {
                    frame.scopes.pop();
                    return Err(Diag::panic(item.value.span, format!("`{}` and `{}` are one value, which a `lock` takes once", items[first].name, item.name)).into());
                }
                let slot = self.static_cell(name, item.value.span)?;
                keys.push(Rc::as_ptr(&slot) as *const () as usize);
                frame.declare(&item.name, Value::Borrow(slot));
                statics.push((name, position));
                continue;
            }
            let holder = self.expr(&item.value, frame)?;
            let Some(held) = held_of(&holder) else { unreachable!("the checker locks only a `shared locked` value") };
            if let Some(first) = taken.iter().position(|other| Rc::ptr_eq(other, &held)) {
                frame.scopes.pop();
                return Err(Diag::panic(item.value.span, format!("`{}` and `{}` are one value, which a `lock` takes once", items[first].name, item.name)).into());
            }
            keys.push(Rc::as_ptr(&held.value) as *const () as usize);
            frame.declare(&item.name, Value::Borrow(held.value.clone()));
            placed.push(item.value.is_place());
            taken.push(held);
        }
        if let Some(when) = when {
            match self.lock_wait(items, when, &taken, &placed, &keys, !statics.is_empty(), source.as_ref(), stmt.span, frame) {
                Err(unwind) => {
                    frame.scopes.pop();
                    return Err(unwind);
                }
                // Cancelled first: the `cancelled` block runs without the locks.
                Ok(true) => {
                    frame.scopes.pop();
                    let cancelled = cancelled.as_ref().expect("the checker gives a token a `cancelled` block");
                    return self.block(cancelled, frame);
                }
                Ok(false) => {}
            }
        }
        self.locking += 1;
        LOCKS.with(|locks| locks.set(locks.get() + 1));
        let flow = self.block(body, frame);
        self.locking -= 1;
        LOCKS.with(|locks| locks.set(locks.get() - 1));
        frame.scopes.pop();
        self.lock_ended(&keys);
        flow
    }

    /// A part of an expression that runs only sometimes: what it makes with no name ends
    /// with it (choice 2349).
    fn part(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let temps = frame.temps.len();
        let value = self.expr(expr, frame)?;
        self.settle(frame, temps)?;
        Ok(value)
    }

    fn condition(&mut self, cond: &'a Expr, frame: &mut Frame) -> Res<bool> {
        match strip(self.expr(cond, frame)?) {
            Value::Bool(value) => Ok(value),
            _ => unreachable!("the checker makes conditions `bool`"),
        }
    }

    /// The cell an expression names. Field access looks through pointers and borrows.
    /// An expression that is not a place gets a temporary cell.
    fn place(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Cell> {
        // A place in raw memory is lent as a window of one item, kept in step with the memory
        // as a window of `Memory.viewRef` is (choice 2380); a bit field, which has no address,
        // is read as a copy.
        if expr.in_raw_memory() {
            let spot = self.raw_place(expr, "read", frame)?;
            if spot.bits.is_some() {
                return Ok(cell(spot.read(self.plain, expr.span)?));
            }
            let value = load(spot.at.addr, &spot.ty, self.plain, expr.span)?;
            let (size, _) = raw::layout(&spot.ty, self.plain);
            let written = bytes_of(&value, &spot.ty, self.plain);
            let held = cell(value);
            let window = Window { items: Items::of(vec![held.clone()]), at: spot.at, item: spot.ty, memory: bytes_at(spot.at.addr, size), cells: written };
            WINDOWS.with(|windows| windows.borrow_mut().push(window));
            return Ok(held);
        }
        match &expr.kind {
            ExprKind::Var(name) => Ok(frame.slot(name)),
            // Read where it lies: no one changes it.
            ExprKind::Const(name) => self.const_cell(name, expr.span),
            ExprKind::Static(name) => self.static_cell(name, expr.span),
            ExprKind::Open { inner, how } => {
                let slot = self.place(inner, frame)?;
                let value = slot.borrow().clone();
                self.open(&value, *how, inner)?;
                Ok(slot)
            }
            ExprKind::Field { recv, index, .. } => {
                let mut target = self.place(recv, frame)?;
                loop {
                    let value = target.borrow().clone();
                    match value {
                        Value::Ptr(inner) | Value::Borrow(inner) => target = inner,
                        Value::Shared(held) => target = held.value.clone(),
                        // A field of a union is read out of its bytes, into a cell of its own.
                        Value::Struct(name, fields) if self.plain.get(&*name).is_some_and(|plain| plain.union) => {
                            let bytes = union_bytes(&fields);
                            let ty = &self.plain[&*name].fields[*index];
                            return Ok(cell(load_in(bytes.as_ptr() as usize, ty, self.plain, expr.span, true)?));
                        }
                        Value::Struct(_, fields) => return Ok(fields[*index].clone()),
                        _ => unreachable!("the checker rules out field access on `null` and non-structs"),
                    }
                }
            }
            // An item kept as bytes is lent out of a cell: its store is made cells (choice 2660).
            ExprKind::Index { .. } => match self.item_spot(expr, frame)? {
                Spot::Cell(slot) => Ok(slot),
                Spot::Item(items, at) => Ok(items.cells()[at].clone()),
            },
            // A value with no name lives until its statement ends (choice 2348).
            _ => {
                let slot = cell(self.expr(expr, frame)?);
                frame.temps.push(slot.clone());
                Ok(slot)
            }
        }
    }

    /// Where `xs[i]` lies: the cell of an item, of a value in a map or of a byte of a text, or
    /// an item of a store of bytes, which is read and written there without a cell.
    fn item_spot(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Spot> {
        let ExprKind::Index { recv, index, .. } = &expr.kind else { unreachable!("an index") };
        let holder = self.place(recv, frame)?;
        let holder = owned(holder.borrow().clone());
        // `xs[^n]` (1921): the count is said as it was written when it is out of range.
        let at = match from_end(index) {
            Some(count) => {
                let length = length_of(&holder);
                let count = self.int(count, frame)?;
                if count < 1 || count > length {
                    return Err(from_end_panic(expr.span, count, length, false).into());
                }
                Value::Int(IntTy::Nint, length - count)
            }
            None => strip(self.expr(index, frame)?),
        };
        if std::ptr::eq(expr, self.capture) {
            if let Value::Int(_, at) = at {
                self.captured = Some((at, at + 1));
            }
        }
        let out_of_range = |at: i128, length: usize| {
            Unwind::from(Diag::panic(expr.span, format!("index {at} is out of range: the length is {length}")))
        };
        // An item of a list, an array or a slice has a way that does not panic (1401).
        let no_item = |at: i128, length: usize| {
            Unwind::from(Diag::panic(expr.span, format!("index {at} is out of range: the length is {length}")).hint("`.get(i)` reads with `null` instead; before a write, compare the index with `.length()`"))
        };
        match (holder, &at) {
            (Value::List(items) | Value::Array(items) | Value::Slice(items), Value::Int(_, at)) if items.is_bytes() => match usize::try_from(*at).ok().filter(|at| *at < items.len()) {
                Some(at) => Ok(Spot::Item(items, at)),
                None => Err(no_item(*at, items.len())),
            },
            (Value::Str(text), Value::Int(_, at)) => match usize::try_from(*at).ok().and_then(|at| text.as_bytes().get(at)) {
                Some(byte) => Ok(Spot::Cell(cell(Value::Int(IntTy::Byte, *byte as i128)))),
                None => Err(out_of_range(*at, text.len())),
            },
            (Value::List(items), Value::Int(_, at)) => {
                let items = items.cells();
                match usize::try_from(*at).ok().and_then(|at| items.get(at)) {
                    Some(item) => Ok(Spot::Cell(item.clone())),
                    None => Err(no_item(*at, items.len())),
                }
            }
            (Value::Array(items) | Value::Slice(items), Value::Int(_, at)) => match usize::try_from(*at).ok().and_then(|at| items.cells().get(at).cloned()) {
                Some(item) => Ok(Spot::Cell(item)),
                None => Err(no_item(*at, items.len())),
            },
            (Value::Bytes(text, start, end), Value::Int(_, at)) => {
                let bytes = &text.as_bytes()[start..end];
                match usize::try_from(*at).ok().and_then(|at| bytes.get(at)) {
                    Some(byte) => Ok(Spot::Cell(byte_cell(*byte))),
                    None => Err(no_item(*at, bytes.len())),
                }
            }
            (Value::Map(entries), key) => match entries.borrow().get(&key_of(key)) {
                Some((_, value)) => Ok(Spot::Cell(value.clone())),
                None => {
                    let shown = self.show(key, true, expr.span)?;
                    Err(Diag::panic(expr.span, format!("key {shown} is not in the map")).as_written()
                        .note("`map.get(key)` gives `null` for a missing key; `map.add(key, value)` puts one in")
                        .into())
                }
            },
            _ => unreachable!("the checker only lets text, lists and maps be indexed"),
        }
    }

    fn expr(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        if !self.windows.kept.is_empty() && matches!(expr.kind, ExprKind::Borrow { .. } | ExprKind::Slice { .. }) && self.windows.kept.contains(&(expr.span.start, expr.span.end)) {
            return self.window_value(expr, frame);
        }
        self.plain_value(expr, frame)
    }

    /// A borrow held apart from another of the same place (choices 2011-2015): the items it
    /// takes are kept, and it panics if it shares one with a borrow still in use.
    fn window_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let step = window_step(expr).expect("the checker holds apart only borrows of items");
        let outer = (std::mem::replace(&mut self.capture, step.step), self.captured.take());
        let value = self.plain_value(expr, frame);
        let items = self.captured.take();
        (self.capture, self.captured) = outer;
        let value = value?;
        let Some((from, to)) = items else { return Ok(value) };
        let key = (expr.span.start, expr.span.end);
        frame.windows.retain(|(each, _)| *each != key);
        frame.windows.push((key, (from, to)));
        for check in self.windows.checks.get(&key).into_iter().flatten() {
            let (_, (other_from, other_to)) = frame.windows.iter().find(|(each, _)| *each == check.other).expect("the checker holds a borrow apart only from one taken before it");
            let (first, end) = (from.max(*other_from), to.min(*other_to));
            if first < end {
                let shared = match end - first {
                    1 => format!("item {first}"),
                    _ => format!("items {first}..{end}"),
                };
                return Err(Diag::panic(expr.span, format!("{}{shared}{}", check.head, check.tail)).into());
            }
        }
        Ok(value)
    }

    fn plain_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        match &expr.kind {
            ExprKind::Int(value, ty) => Ok(Value::Int(*ty, *value)),
            ExprKind::Float(text, ty) => Ok(Value::Float(*ty, float_literal(text, *ty))),
            ExprKind::Bool(value) => Ok(Value::Bool(*value)),
            ExprKind::Str(text) => Ok(Value::Str(text.as_str().to_string().into())),
            ExprKind::Null => Ok(Value::Null),
            ExprKind::Field { .. } | ExprKind::Index { .. } if expr.in_raw_memory() => self.raw_read(expr, frame),
            // A moved value leaves its place empty, as it does in compiled code: what is left
            // behind would otherwise count as one more owner of a `shared` value. A moved
            // writer is the only one that writes its buffer, when it is dropped.
            ExprKind::Var(_) | ExprKind::Field { .. } if expr.moved => Ok(self.place(expr, frame)?.replace(Value::Null)),
            // A `$"..."` kept in a variable is written each time the variable is used (choice 2343).
            ExprKind::Var(name) if expr.ty == Ty::Fmt => match fresh(&frame.slot(name).borrow()) {
                Value::FmtKept(line) => {
                    let mut text = String::new();
                    self.write_pieces(&line, &mut text)?;
                    Ok(Value::Fmt(text.into()))
                }
                value => Ok(value),
            },
            ExprKind::Index { .. } => match self.item_spot(expr, frame)? {
                Spot::Cell(slot) => Ok(fresh(&slot.borrow())),
                Spot::Item(items, at) => Ok(items.get(at).expect("an item in range")),
            },
            ExprKind::Var(_) | ExprKind::Field { .. } => {
                let value = fresh(&self.place(expr, frame)?.borrow());
                Ok(value)
            }
            ExprKind::Unary(UnOp::Neg, _) => self.unary_value(expr, frame),
            ExprKind::Unary(UnOp::Not, operand) => Ok(Value::Bool(!self.condition(operand, frame)?)),
            ExprKind::Unary(UnOp::BitNot, operand) => match strip(self.expr(operand, frame)?) {
                Value::Int(ty, value) => Ok(Value::Int(ty, ty.wrap(!value))),
                // The flags of the enum that the set does not have.
                Value::Enum(owner, bits, none) => {
                    let all = self.flag_bits(&owner, expr.span)?;
                    Ok(Value::Enum(owner, !bits & all, none))
                }
                _ => unreachable!("the checker makes the operand an integer or a set of flags"),
            },
            ExprKind::Binary(BinOp::And | BinOp::Or, ..) => self.binary_value3(expr, frame),
            // `p + n`: `n` items further on.
            ExprKind::Binary(..) if matches!(expr.ty, Ty::Raw(_)) => self.binary_value2(expr, frame),
            // Two addresses, or one and `null`.
            ExprKind::Binary(_, left, right) if matches!(left.ty.strip_borrow(), Ty::CFunc(..)) || matches!(right.ty.strip_borrow(), Ty::CFunc(..)) => {
                self.c_functions_equal(expr, frame)
            }
            ExprKind::Binary(_, left, right) if matches!(left.ty.strip_borrow(), Ty::Raw(_)) || matches!(right.ty.strip_borrow(), Ty::Raw(_)) => self.binary_value(expr, frame),
            ExprKind::Binary(op, left, right) => {
                let left = strip(self.expr(left, frame)?);
                let right = strip(self.expr(right, frame)?);
                // Two integers, the most common, go straight to the arithmetic.
                if let (Value::Int(..), Value::Int(..)) = (&left, &right) {
                    return Ok(binary(*op, left, right, expr.span).map_err(|diag| self.hinted(diag))?);
                }
                self.binary(*op, left, right, expr.span)
            }
            ExprKind::Char(value) => Ok(Value::Char(*value)),
            ExprKind::Call { .. } => self.call_value(expr, frame),
            ExprKind::Method { .. } => self.method_value(expr, frame),
            _ => self.expr_rare(expr, frame),
        }
    }

    #[inline(never)]
    fn raw_read(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        Ok(self.raw_place(expr, "read", frame)?.read(self.plain, expr.span)?)
    }

    /// Two addresses of C functions, or one and `null`.
    #[inline(never)]
    fn c_functions_equal(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Binary(op, left, right) = &expr.kind else { unreachable!() };
        let left = raw_of(&strip(self.expr(left, frame)?));
        let right = raw_of(&strip(self.expr(right, frame)?));
        Ok(Value::Bool((left.addr == right.addr) == (*op == BinOp::Eq)))
    }

    /// What the program writes less often, apart from `plain_value`, so that the frame of
    /// the walk every call goes through stays small (choice 1823).
    #[inline(never)]
    fn expr_rare(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        match &expr.kind {
            ExprKind::Interp(..) => self.interp_value(expr, frame),
            // `Channel<T>(n)`: the end that receives, of a channel with room for `n` items.
            ExprKind::Collection { ty, .. } if ty.name == "Channel" => self.collection_value2(expr, frame),
            ExprKind::Collection { .. } => self.collection_value(expr, frame),
            ExprKind::Unsafe(inner) => self.expr(inner, frame),
            // `(ref State)data`: the value whose address `Memory.addressOf` gave, if it is
            // still there and of that type.
            ExprKind::RawCast { .. } if expr.ty.is_borrow() => self.raw_cast_value2(expr, frame),
            ExprKind::RawCast { .. } => self.raw_cast_value(expr, frame),
            // `Memory.allocate<T>(n)`
            ExprKind::Allocate { .. } => self.allocate_value(expr, frame),
            ExprKind::Array { .. } => self.array_value(expr, frame),
            ExprKind::Slice { .. } => self.slice_value(expr, frame),
            ExprKind::Cast { .. } => self.cast_value(expr, frame),
            // A union is its bytes: zero, with the one field given written over them.
            ExprKind::StructLit { name, .. } if self.plain.get(name.as_str()).is_some_and(|plain| plain.union) => self.struct_lit_value2(expr, frame),
            ExprKind::StructLit { .. } => self.struct_lit_value(expr, frame),
            // `(a, b)`: a struct with no name whose fields are the items, in their order.
            ExprKind::Tuple(items) => {
                let mut cells = Vec::with_capacity(items.len());
                for item in items {
                    cells.push(cell(self.expr(item, frame)?));
                }
                Ok(Value::Struct(TUPLE.into(), Fields::plain(cells)))
            }
            // The value of `base`, owned here, with the fields written given anew: what they
            // held is dropped as each is replaced.
            ExprKind::With { .. } => self.with_value(expr, frame),
            // A borrow of a place that is itself a borrow (`ref position` with a `ref nint position`)
            // is one of what that looks at, as its type says: a chain of borrows a recursion passes
            // on made each step read through every one before it.
            // An item kept as bytes is lent to read as a copy, which no one can tell apart: nothing
            // writes it while it is lent.
            ExprKind::Borrow { mutable: false, expr: inner } if matches!(inner.kind, ExprKind::Index { .. }) && !inner.in_raw_memory() => match self.item_spot(inner, frame)? {
                Spot::Cell(slot) => Ok(Value::Borrow(behind_borrows(slot))),
                Spot::Item(items, at) => Ok(Value::Borrow(cell(items.get(at).expect("an item in range")))),
            },
            ExprKind::Borrow { expr: inner, .. } => Ok(Value::Borrow(behind_borrows(self.place(inner, frame)?))),
            ExprKind::IsNull { expr: inner, negated } => {
                let is_null = matches!(strip(self.expr(inner, frame)?), Value::Null);
                Ok(Value::Bool(is_null != *negated))
            }
            ExprKind::Coalesce { on_result: false, .. } => self.coalesce_value(expr, frame),
            ExprKind::Coalesce { left, right, on_result: true } => match self.expr(left, frame)? {
                Value::Enum(_, 0, fields) => Ok(fields[0].borrow().clone()),
                _ => self.part(right, frame),
            },
            ExprKind::Try { .. } => self.try_value(expr, frame),
            ExprKind::Return(value) => {
                let value = match value {
                    Some(expr) => self.expr(expr, frame)?,
                    None => Value::Void,
                };
                Err(Unwind::Return(value))
            }
            ExprKind::Variant { owner, index, args } => {
                let cells = self.values(args, frame)?.into_iter().map(cell).collect();
                Ok(Value::Enum(owner.as_str().into(), *index, Rc::new(cells)))
            }
            ExprKind::Unbox(..) => self.unbox_value(expr, frame),
            ExprKind::IsVariant { .. } => self.is_variant_value(expr, frame),
            ExprKind::Match { .. } => self.match_value(expr, frame),
            ExprKind::Select { .. } => self.select_value(expr, frame),
            // The names of an `is` in the condition last until the arm is done.
            ExprKind::Cond { cond, then, els } => {
                let depth = frame.scopes.len();
                frame.scopes.push(Scope::default());
                let arm = if self.condition(cond, frame)? { then } else { els };
                let temps = frame.temps.len();
                let value = self.expr(arm, frame);
                frame.scopes.truncate(depth);
                let value = value?;
                self.settle(frame, temps)?;
                Ok(value)
            }
            // `await f(x)` of an async function runs it here, as part of this task.
            ExprKind::Await(..) => self.await_value(expr, frame),
            ExprKind::FuncRef(name) if matches!(expr.ty, Ty::CFunc(..)) => Ok(Value::Raw(RawPtr { addr: self.io.ffi.address(name), block: None })),
            ExprKind::FuncRef(name) => Ok(Value::Func(name.as_str().into())),
            // C owns the memory of its variable, so it is not checked as a block.
            ExprKind::CVar(name) => Ok(Value::Raw(RawPtr { addr: self.io.ffi.variable(name), block: None })),
            ExprKind::Constant { ty, name } => Ok(constant(ty, name)),
            ExprKind::Const(name) => Ok(fresh(&self.const_cell(name, expr.span)?.borrow())),
            // A `read` borrow of the one value, or a copy of a number.
            ExprKind::Static(name) => {
                let slot = self.static_cell(name, expr.span)?;
                match expr.ty {
                    Ty::Read(_) => Ok(Value::Borrow(slot)),
                    _ => Ok(slot.borrow().clone()),
                }
            }
            ExprKind::Embed(index) => Ok(byte_array(self.consts.embeds[*index].bytes.as_ref().expect("read before the checker runs"))),
            ExprKind::Widen(ty, inner) => match self.expr(inner, frame) {
                Ok(value) => Ok(convert(strip(value), ty)),
                // An overflow before the widening names the wider type as the way out.
                Err(Unwind::Stop(mut stop)) => {
                    if let Stop::Diag(diag) = &mut *stop {
                        if diag.kind == crate::diag::Kind::Panic && diag.msg.starts_with("overflow: ") && diag.hint.is_some() {
                            if let Some((_, hint)) = crate::check::widened_arithmetic(self.src, ty, inner).filter(|(spans, _)| spans.contains(&diag.span)) {
                                diag.hint = Some(hint);
                            }
                        }
                    }
                    Err(Unwind::Stop(stop))
                }
                Err(other) => Err(other),
            },
            ExprKind::Load(inner) => Ok(fresh(&owned(self.expr(inner, frame)?))),
            // `Memory.offsetOf<T>(header.length)`: where each field of the path starts in the one
            // that holds it, added up, as this machine lays them out.
            ExprKind::SizeOf { path, .. } if !path.is_empty() => {
                let offset: usize = path.iter().map(|step| raw::places(&step.owner, self.plain)[step.index].byte()).sum();
                Ok(Value::Int(IntTy::Nint, offset as i128))
            }
            ExprKind::SizeOf { align, of, .. } => {
                let (size, alignment) = raw::layout(of, self.plain);
                Ok(Value::Int(IntTy::Nint, if *align { alignment } else { size } as i128))
            }
            ExprKind::AsSlice(inner) => match owned(self.expr(inner, frame)?) {
                bytes @ Value::Bytes(..) => Ok(bytes),
                other => Ok(Value::Slice(cells_of(&other))),
            },
            // A value of an interface is the value it was: the value knows its type.
            ExprKind::AsInterface { inner, .. } => self.expr(inner, frame),
            ExprKind::New(inner) => Ok(Value::Ptr(cell(self.expr(inner, frame)?))),
            // An atomic value is kept as the value itself: one task runs at a time.
            ExprKind::Atomic(inner) => self.expr(inner, frame),
            ExprKind::NewShared { value, checked, .. } => Ok(Value::Shared(Held::new(self.expr(value, frame)?, *checked, expr.span))),
            ExprKind::Open { inner, how } => {
                let value = self.expr(inner, frame)?;
                self.open(&value, *how, inner)?;
                Ok(value)
            }
            ExprKind::Within(inner) => {
                let mark = self.guards.len();
                let value = self.expr(inner, frame);
                self.guards.truncate(mark);
                value
            }
            ExprKind::Share(inner) => Ok(match strip(self.expr(inner, frame)?) {
                Value::Shared(held) => Value::Shared(held),
                Value::Weak(looked) => looked.upgrade().map_or(Value::Null, Value::Shared),
                Value::Null => Value::Null,
                _ => unreachable!("the checker lets `share` take only `shared` and `weak` values"),
            }),
            ExprKind::WeakOf(inner) => Ok(match strip(self.expr(inner, frame)?) {
                Value::Shared(held) => Value::Weak(Rc::downgrade(&held)),
                Value::Weak(looked) => Value::Weak(looked),
                Value::Null => Value::Null,
                _ => unreachable!("the checker lets `weak` take only `shared` and `weak` values"),
            }),
            _ => unreachable!("`plain_value` takes the others"),
        }
    }

    #[inline(never)]
    fn interp_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Interp(parts) = &expr.kind else { unreachable!() };
        // The values are computed first, from left to right; they are written after that, so
        // a `format` method runs when every value of the line is there.
        let pieces = self.interp_pieces(parts, frame)?;
        let mut text = String::new();
        self.write_pieces(&pieces, &mut text)?;
        Ok(Value::Fmt(text.into()))
    }

    /// The values of a `$"..."`, computed from left to right, with the text between them. A
    /// `$"..."` inside it, written there or kept in a variable, is part of the line (choices
    /// 2342, 2343): its values are among the others, and it is written with them.
    fn interp_pieces(&mut self, parts: &'a [InterpPart], frame: &mut Frame) -> Res<Vec<FmtPiece>> {
        let mut pieces = Vec::with_capacity(parts.len());
        for part in parts {
            pieces.push(match part {
                InterpPart::Text(text) => FmtPiece::Text(text.as_str().into()),
                InterpPart::Expr(Expr { kind: ExprKind::Interp(inner), .. }, spec) => FmtPiece::Line(Rc::new(self.interp_pieces(inner, frame)?), *spec),
                InterpPart::Expr(inner @ Expr { kind: ExprKind::Var(name), .. }, spec) if inner.ty == Ty::Fmt => match fresh(&frame.slot(name).borrow()) {
                    Value::FmtKept(line) => FmtPiece::Line(line, *spec),
                    value => FmtPiece::Value(value, *spec, inner.span),
                },
                InterpPart::Expr(inner, spec) => FmtPiece::Value(self.expr(inner, frame)?, *spec, inner.span),
            });
        }
        Ok(pieces)
    }

    /// Writes what `interp_pieces` gave, each value as its spec says.
    fn write_pieces(&mut self, pieces: &[FmtPiece], text: &mut String) -> Res<()> {
        for piece in pieces {
            let (shown, spec) = match piece {
                FmtPiece::Text(piece) => {
                    text.push_str(piece);
                    continue;
                }
                FmtPiece::Value(value, spec, span) => (
                    match spec.and_then(|spec| spec.letter) {
                        Some((letter, digits)) => written_as(&owned(value.clone()), letter, digits.unwrap_or(letter.default_digits()) as usize),
                        None => self.show(value, false, *span)?,
                    },
                    spec,
                ),
                FmtPiece::Line(line, spec) => {
                    let mut inner = String::new();
                    self.write_pieces(line, &mut inner)?;
                    (inner, spec)
                }
            };
            let width = spec.map_or(0, |spec| spec.width);
            let fill = (width.unsigned_abs() as usize).saturating_sub(shown.chars().count());
            if width > 0 {
                text.extend(std::iter::repeat_n(' ', fill));
            }
            text.push_str(&shown);
            if width < 0 {
                text.extend(std::iter::repeat_n(' ', fill));
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn collection_value2(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Collection { args, .. } = &expr.kind else { unreachable!() };
        let Value::Int(_, room) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker makes the room an `nint`") };
        if room < 1 {
            return Err(Diag::panic(args[0].span, format!("a channel has room for at least one item, and this is {room}")).into());
        }
        let chan = Rc::new(Chan { items: RefCell::new(VecDeque::new()), room: usize::try_from(room).unwrap_or(usize::MAX), senders: std::cell::Cell::new(0), receivers: std::cell::Cell::new(0) });
        Ok(Value::Chan(ChanEnd::new(&chan, false)))
    }

    #[inline(never)]
    fn collection_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Collection { ty, items, .. } = &expr.kind else { unreachable!() };
        let given = items.iter().flatten();
        if ty.name == "List" {
            let mut values = Vec::new();
            for item in given {
                values.push(self.expr(&item.values[0], frame)?);
            }
            // An empty list of numbers keeps the bytes of what is added to it.
            if values.is_empty() {
                if let Some(empty) = items_in(&expr.ty).and_then(|item| Items::empty(item, 0)) {
                    return Ok(Value::List(empty));
                }
            }
            return Ok(Value::List(Items::of_values(values)));
        }
        if ty.name == "HashSet" {
            let mut set = Table::new();
            for item in given {
                let value = strip(self.expr(&item.values[0], frame)?);
                set.insert(key_of(&value), value);
            }
            return Ok(Value::Set(Rc::new(RefCell::new(set))));
        }
        let mut entries = Entries::new();
        for item in given {
            let key = strip(self.expr(&item.values[0], frame)?);
            let value = self.expr(&item.values[1], frame)?;
            if let Err(key) = map_add(&mut entries, key, value) {
                let shown = self.show(&key, true, item.span)?;
                return Err(already_in_map(&shown, item.span).into());
            }
        }
        Ok(Value::Map(Rc::new(RefCell::new(entries))))
    }

    /// A panic with the hint the checker wrote for its place, where it wrote one: arithmetic on a
    /// distinct type, whose usual hint names methods the type does not have (`Program::hints`).
    #[cold]
    fn hinted(&self, mut diag: Diag) -> Diag {
        if let (true, Some(hint)) = (diag.hint.is_some(), self.hints.get(&(diag.span.start, diag.span.end))) {
            diag.hint = Some(hint.clone());
        }
        diag
    }

    #[inline(never)]
    fn unary_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Unary(UnOp::Neg, operand) = &expr.kind else { unreachable!() };
        match strip(self.expr(operand, frame)?) {
            Value::Int(ty, value) => {
                if !ty.fits(-value) {
                    return Err(self
                        .hinted(Diag::panic(expr.span, format!("overflow: -({value}) does not fit in {}", ty.name())).hint("`tryNegate` gives `null` instead, and `wrappingNegate` wraps around"))
                        .into());
                }
                Ok(Value::Int(ty, -value))
            }
            Value::Float(ty, value) => Ok(Value::Float(ty, -value)),
            _ => unreachable!("the checker makes the operand a number"),
        }
    }

    #[inline(never)]
    fn binary_value3(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Binary(op @ (BinOp::And | BinOp::Or), left, right) = &expr.kind else { unreachable!() };
        let left_value = self.condition(left, frame)?;
        // Short circuit: when the left side decides the result, the right side does not run.
        if left_value == (*op == BinOp::Or) {
            return Ok(Value::Bool(left_value));
        }
        let temps = frame.temps.len();
        let right = self.condition(right, frame)?;
        self.settle(frame, temps)?;
        Ok(Value::Bool(right))
    }

    #[inline(never)]
    fn binary_value2(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Binary(op, left, right) = &expr.kind else { unreachable!() };
        let Ty::Raw(item) = &expr.ty else { unreachable!("tested above") };
        let base = raw_of(&strip(self.expr(left, frame)?));
        let count = self.int(right, frame)?;
        let (size, _) = raw::layout(item, self.plain);
        let count = if *op == BinOp::Sub { count.wrapping_neg() } else { count };
        Ok(Value::Raw(base.offset(count.wrapping_mul(size as i128))))
    }

    #[inline(never)]
    fn binary_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Binary(op, left, right) = &expr.kind else { unreachable!() };
        let item = match left.ty.strip_borrow() {
            Ty::Raw(item) => (**item).clone(),
            _ => Ty::Void,
        };
        let left = raw_of(&strip(self.expr(left, frame)?));
        let right = raw_of(&strip(self.expr(right, frame)?));
        Ok(match op {
            BinOp::Lt => Value::Bool(left.addr < right.addr),
            BinOp::Le => Value::Bool(left.addr <= right.addr),
            BinOp::Gt => Value::Bool(left.addr > right.addr),
            BinOp::Ge => Value::Bool(left.addr >= right.addr),
            // Two pointers into two blocks have nothing between them to count.
            BinOp::Sub => {
                if let (Some(a), Some(b)) = (left.block, right.block) {
                    if a != b {
                        return Err(Diag::panic(expr.span, "the items between two pointers are counted, and the two point into two blocks of raw memory").into());
                    }
                }
                let (size, _) = raw::layout(&item, self.plain);
                let bytes = left.addr as i128 - right.addr as i128;
                Value::Int(IntTy::Nint, if size == 0 { 0 } else { bytes / size as i128 })
            }
            _ => Value::Bool((left.addr == right.addr) == (*op == BinOp::Eq)),
        })
    }

    #[inline(never)]
    fn raw_cast_value2(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::RawCast { expr: inner, .. } = &expr.kind else { unreachable!() };
        let pointer = raw_of(&strip(self.expr(inner, frame)?));
        let wanted = expr.ty.strip_borrow();
        let lent = if matches!(expr.ty, Ty::Ref(_)) { "ref" } else { "read" };
        let found = ADDRESSES.with(|given| given.borrow().get(&pointer.addr).cloned());
        let why = match found {
            _ if pointer.addr == 0 => format!("`({lent} {wanted})` is given an address that is `null`"),
            None => format!("`({lent} {wanted})` is given an address that `Memory.addressOf` did not give"),
            Some((_, ty)) if ty != *wanted => format!("`({lent} {wanted})` is given the address of a `{ty}`"),
            Some((held, ty)) => match held.upgrade() {
                None => format!("`({lent} {wanted})` is given the address of a value that has ended"),
                Some(held) if matches!(*held.borrow(), Value::Null) && !matches!(ty, Ty::Nullable(_)) => {
                    format!("`({lent} {wanted})` is given the address of a value that was moved away")
                }
                Some(held) => return Ok(Value::Borrow(held)),
            },
        };
        Err(Diag::panic(expr.span, why).into())
    }

    #[inline(never)]
    fn raw_cast_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::RawCast { expr: inner, .. } = &expr.kind else { unreachable!() };
        Ok(match strip(self.expr(inner, frame)?) {
            Value::Null => Value::Null,
            // A number made into a pointer finds the block of the pointer it was made from, or
            // the one it lies in (#42).
            Value::Int(_, number) => Value::Raw(raw::from_number(number as i64 as usize)),
            pointer => Value::Raw(raw_of(&pointer)),
        })
    }

    #[inline(never)]
    fn allocate_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Allocate { args, .. } = &expr.kind else { unreachable!() };
        let Ty::Raw(item) = &expr.ty else { unreachable!("the checker gives a raw pointer") };
        let count = self.int(&args[0], frame)?;
        if count < 0 {
            return Err(Diag::panic(expr.span, format!("`Memory.allocate` is given a count below 0: {count}")).into());
        }
        let (size, align) = raw::layout(item, self.plain);
        match raw::allocate(count as usize, size, align) {
            Ok(pointer) => Ok(Value::Raw(pointer)),
            Err(raw::AllocError::TooLarge) => {
                Err(Diag::panic(expr.span, format!("`Memory.allocate` is asked for more memory than an address can count: {count} items of `{item}`")).into())
            }
            Err(raw::AllocError::OutOfMemory) => Err(Diag::panic(expr.span, format!("`Memory.allocate` found no memory for {count} items of `{item}`")).into()),
        }
    }

    #[inline(never)]
    fn array_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Array { args, items, .. } = &expr.kind else { unreachable!() };
        let Ty::Array(item, length) = &expr.ty else { unreachable!("the checker gives an array its type") };
        // An array the checker allows may still be more than the memory holds: that is
        // a panic, as in compiled code, not an abort.
        let no_memory = || Unwind::from(Diag::panic(expr.span, format!("there is no memory for an array of {length} items")));
        if let Some(items) = items {
            let mut values = Vec::new();
            for given in items {
                values.push(self.expr(given, frame)?);
            }
            return Ok(Value::Array(Items::of_values(values)));
        }
        let value = match args.first() {
            Some(value) => Some(strip(self.expr(value, frame)?)),
            None => None,
        };
        // Numbers, truths and characters are kept as their bytes; any other item in a cell of
        // its own.
        if !matches!(**item, Ty::Array(..)) {
            let one = match &value {
                Some(value) => value.clone(),
                None => zero(item),
            };
            if let Some(made) = Items::filled(&one, *length) {
                return made.map(Value::Array).ok_or_else(no_memory);
            }
        }
        let mut cells = Vec::new();
        if cells.try_reserve_exact(*length).is_err() {
            return Err(no_memory());
        }
        match value {
            Some(value) => cells.extend((0..*length).map(|_| cell(filled(item, &value)))),
            None => cells.extend((0..*length).map(|_| cell(zero(item)))),
        }
        Ok(Value::Array(Items::of(cells)))
    }

    #[inline(never)]
    fn slice_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Slice { recv, from, to } = &expr.kind else { unreachable!() };
        // The items where they are, not a copy of them: a place is looked into.
        let holder = match recv.is_place() {
            true => owned(self.place(recv, frame)?.borrow().clone()),
            false => owned(self.expr(recv, frame)?),
        };
        // A list's length and its part are read where it is: copying all of its cells to
        // cut a few out would make each slice of a long list as slow as the list is long.
        let length = length_of(&holder);
        // `xs[a..^n]` (1921): an end from the end lies from 0 to the length back.
        let mut bound = |end: &'a Expr, this: &mut Self| -> Res<i128> {
            let Some(count) = from_end(end) else { return this.int(end, frame) };
            let count = this.int(count, frame)?;
            if count < 0 || count > length {
                return Err(from_end_panic(expr.span, count, length, true).into());
            }
            Ok(length - count)
        };
        let from = match from {
            Some(from) => bound(from, self)?,
            None => 0,
        };
        let to = match to {
            Some(to) => bound(to, self)?,
            None => length,
        };
        // An end that lies outside is said first: `xs[4..]` on three items is out of
        // range, not a range that ends before it starts.
        if from < 0 || from > length || to < 0 || to > length {
            return Err(Diag::panic(expr.span, format!("range {from}..{to} is out of range: the length is {length}")).into());
        }
        if from > to {
            return Err(Diag::panic(expr.span, format!("range {from}..{to} ends before it starts")).into());
        }
        if std::ptr::eq(expr, self.capture) {
            self.captured = Some((from, to));
        }
        if let Value::Bytes(text, start, _) = holder {
            return Ok(Value::Bytes(text, start + from as usize, start + to as usize));
        }
        let Value::Str(text) = holder else {
            let part = match &holder {
                Value::List(items) | Value::Array(items) | Value::Slice(items) => items.part(from as usize, to as usize),
                other => cells_of(other).part(from as usize, to as usize),
            };
            return Ok(Value::Slice(part));
        };
        let (start, end) = (from as usize, to as usize);
        if let Some(cut) = [start, end].into_iter().find(|at| !text.is_char_boundary(*at)) {
            let inside = text.char_indices().take_while(|(at, _)| *at < cut).last().expect("a character starts before the cut");
            let (first, last) = (inside.0, inside.0 + inside.1.len_utf8());
            return Err(Diag::panic(expr.span, format!("range {from}..{to} cuts a character in half"))
                .note(format!("`{}` takes bytes {first}..{last}; a `string` is always valid UTF-8", inside.1))
                .into());
        }
        // A window in the design; a copy here, which cannot be told apart.
        Ok(Value::Str(text[start..end].to_string().into()))
    }

    #[inline(never)]
    fn cast_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Cast { ty, expr: inner } = &expr.kind else { unreachable!() };
        // A vector is held as the array it was made from, and the cast copies it (2418).
        if matches!(ty, Ty::Vector(..) | Ty::Array(..)) {
            return Ok(fresh(&strip(self.expr(inner, frame)?)));
        }
        match (strip(self.expr(inner, frame)?), ty) {
            (Value::Raw(pointer), Ty::Int(to)) => {
                raw::remember(pointer);
                Ok(match to {
                    IntTy::Nint => Value::Int(IntTy::Nint, pointer.addr as isize as i128),
                    _ => Value::Int(IntTy::Nuint, pointer.addr as i128),
                })
            }
            (Value::Null, Ty::Int(to)) => Ok(Value::Int(*to, 0)),
            // The bits of a set of flags, which the checker writes for `Access.Read` and
            // `Access.none()`: they stand where the variant of another enum does.
            (Value::Int(_, bits), Ty::Enum(owner)) => Ok(Value::Enum(owner.as_str().into(), bits as usize, Rc::new(Vec::new()))),
            (Value::Int(_, value), Ty::Int(to)) if to.fits(value) => Ok(Value::Int(*to, value)),
            (Value::Int(_, value), Ty::Int(to)) => Err(self
                .hinted(
                    Diag::panic(expr.span, format!("value {value} does not fit in {}", to.name()))
                        .hint(format!("`tryTo{0}()` gives `null` when the value does not fit, and `wrappingTo{0}()` cuts it to size", to.title())),
                )
                .into()),
            (Value::Float(_, value), Ty::Int(to)) if float_fits(value, *to) => Ok(Value::Int(*to, value.trunc() as i128)),
            (Value::Float(from, value), Ty::Int(to)) => {
                Err(self
                    .hinted(
                        Diag::panic(expr.span, format!("value {} does not fit in {}", show_float(value, from), to.name()))
                            .hint(format!("`tryTo{0}()` gives `null` when the value does not fit, and `saturatingTo{0}()` the nearest end", to.title())),
                    )
                    .into())
            }
            // A code that is no character panics in every build: a text holds characters only.
            (Value::Int(_, value), Ty::Char) => match crate::check::char_of(value) {
                Some(found) => Ok(Value::Char(found)),
                None => Err(Diag::panic(expr.span, format!("{} is not the code of a character", code_shown(value)))
                    .hint("`tryToChar()` gives `null` when no character has the code")
                    .into()),
            },
            (Value::Char(value), Ty::Char) => Ok(Value::Char(value)),
            (Value::Char(value), Ty::Int(to)) if to.fits(value as i128) => Ok(Value::Int(*to, value as i128)),
            (Value::Char(value), Ty::Int(to)) => Err(Diag::panic(expr.span, format!("value {} does not fit in {}", value as u32, to.name()))
                .hint(format!("`(int)` in place of `({})` holds the code of every character", to.name()))
                .into()),
            (value, to) => Ok(convert(value, to)),
        }
    }

    #[inline(never)]
    fn struct_lit_value2(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::StructLit { name, fields, .. } = &expr.kind else { unreachable!() };
        let value = self.expr(&fields[0].value, frame)?;
        let ty = Ty::Struct(name.clone());
        let (size, _) = raw::layout(&ty, self.plain);
        let mut bytes = vec![0u8; size];
        remember_pointer(&value);
        let given = bytes_of(&value, &self.plain[name.as_str()].fields[fields[0].index], self.plain);
        bytes[..given.len()].copy_from_slice(&given);
        Ok(union_value(name, &bytes))
    }

    #[inline(never)]
    fn struct_lit_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::StructLit { name, fields, .. } = &expr.kind else { unreachable!() };
        let mut cells: Vec<Option<Cell>> = vec![None; fields.len()];
        for init in fields {
            let value = self.expr(&init.value, frame)?;
            if let Some(width) = self.plain.get(name.as_str()).and_then(|plain| plain.bits[init.index]) {
                fits_bits(&value, width, init.value.span)?;
            }
            cells[init.index] = Some(cell(value));
        }
        let cells = cells.into_iter().map(|field| field.expect("the checker requires every field")).collect();
        // One of an `IDisposable` type is disposed of when its last owner lets it go. (A const
        // is given its value before the structs made of generic ones are there: no such value
        // is of an `IDisposable` type.)
        let disposed_as = self.structs.get(name.as_str()).is_some_and(|decl| decl.disposable()).then(|| name.as_str().into());
        Ok(Value::Struct(name.as_str().into(), Rc::new(Fields { cells, disposed_as })))
    }

    #[inline(never)]
    fn with_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::With { base, fields } = &expr.kind else { unreachable!() };
        let Value::Struct(name, old) = self.expr(base, frame)? else { unreachable!("the checker gives `with` a struct") };
        let mut values: Vec<Value> = match Rc::try_unwrap(old) {
            // Moved here: the value is this one, so it is not disposed of.
            Ok(mut whole) => {
                whole.disposed_as = None;
                std::mem::take(&mut whole.cells).into_iter().map(|field| field.borrow().clone()).collect()
            }
            Err(copied) => copied.cells.iter().map(|field| field.borrow().clone()).collect(),
        };
        for init in fields {
            let value = self.expr(&init.value, frame)?;
            if let Some(width) = self.plain.get(&*name).and_then(|plain| plain.bits[init.index]) {
                fits_bits(&value, width, init.value.span)?;
            }
            drop(std::mem::replace(&mut values[init.index], value));
        }
        let disposed_as = self.structs[&*name].disposable().then(|| name.clone());
        Ok(Value::Struct(name, Rc::new(Fields { cells: values.into_iter().map(cell).collect(), disposed_as })))
    }

    #[inline(never)]
    fn coalesce_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Coalesce { left, right, on_result: false } = &expr.kind else { unreachable!() };
        let value = self.expr(left, frame)?;
        if matches!(strip(value.clone()), Value::Null) {
            self.part(right, frame)
        } else {
            Ok(value)
        }
    }

    #[inline(never)]
    fn try_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Try { expr: inner, kind } = &expr.kind else { unreachable!() };
        let value = self.expr(inner, frame)?;
        match (kind, value) {
            (TryKind::Null, Value::Null) => Err(Unwind::Return(Value::Null)),
            (TryKind::Null, value) => Ok(value),
            (TryKind::Result(_), Value::Enum(_, 0, fields)) => Ok(fields.first().map_or(Value::Void, |field| field.borrow().clone())),
            (TryKind::Result(convert), Value::Enum(result, _, fields)) => {
                let mut cause = fields[0].borrow().clone();
                if let Some((owner, variant)) = convert {
                    cause = Value::Enum(owner.as_str().into(), *variant, Rc::new(vec![cell(cause)]));
                }
                Err(Unwind::Return(Value::Enum(result, 1, Rc::new(vec![cell(cause)]))))
            }
            _ => unreachable!("the checker only lets `try` open a `Result` or a `T?`"),
        }
    }

    #[inline(never)]
    fn unbox_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Unbox(inner) = &expr.kind else { unreachable!() };
        match self.expr(inner, frame)? {
            Value::Borrow(target) => match &*behind_borrows(target).borrow() {
                Value::Ptr(owned) => Ok(Value::Borrow(owned.clone())),
                Value::Shared(held) => Ok(Value::Borrow(held.value.clone())),
                _ => unreachable!("the checker only unboxes a borrow of a pointer"),
            },
            _ => unreachable!("the checker only unboxes a borrow"),
        }
    }

    #[inline(never)]
    fn is_variant_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::IsVariant { expr: inner, negated, pattern, .. } = &expr.kind else { unreachable!() };
        let value = cell(self.expr(inner, frame)?);
        // `is` only looks, so the names borrow.
        let mut binds = Vec::new();
        let found = fits(pattern, &value, true, &mut binds);
        if found {
            for (name, bound) in binds {
                frame.scopes.last_mut().expect("an open scope").insert(name, cell(bound));
            }
        }
        Ok(Value::Bool(found != *negated))
    }

    #[inline(never)]
    fn match_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Match { subject, arms, borrowed } = &expr.kind else { unreachable!() };
        let mut subject = Subject(Some(cell(self.expr(subject, frame)?)));
        let depth = frame.scopes.len();
        for arm in arms {
            let Some(held) = &subject.0 else { unreachable!("it is let go only once an arm is chosen") };
            frame.scopes.push(Scope::default());
            // `var other` takes the value as it was given; any other pattern looks inside.
            let mut binds = Vec::new();
            let fits = match &arm.pattern.kind {
                PatternKind::Bind(name) => {
                    binds.push((name.clone(), held.borrow().clone()));
                    true
                }
                _ => fits(&arm.pattern, held, *borrowed, &mut binds),
            };
            if fits {
                for (name, bound) in binds {
                    frame.declare(&name, bound);
                }
            }
            let chosen = fits
                && match &arm.guard {
                    Some(guard) => {
                        let temps = frame.temps.len();
                        let test = self.condition(guard, frame)?;
                        self.settle(frame, temps)?;
                        test
                    }
                    None => true,
                };
            if chosen {
                // An owned value is taken apart as the arm starts: the names hold what they
                // took, and what the pattern passed over is let go now, before the body, as in
                // compiled code. A borrowed one stays: the names point into it.
                if !*borrowed {
                    if let Some(held) = subject.0.take() {
                        let_go_cell(held);
                        self.disposals()?;
                    }
                }
                for stmt in &arm.body {
                    match self.stmt(stmt, frame)? {
                        Flow::Next => {}
                        Flow::Break(label) => return Err(Unwind::Break(label)),
                        Flow::Continue(label) => return Err(Unwind::Continue(label)),
                        Flow::Return(value) => return Err(Unwind::Return(value)),
                    }
                }
                // An arm runs only sometimes: what its value made with no name ends with it
                // (choice 2349).
                let temps = frame.temps.len();
                let result = match &arm.value {
                    Some(value) => self.expr(value, frame)?,
                    None => Value::Void,
                };
                frame.scopes.truncate(depth);
                self.settle(frame, temps)?;
                return Ok(result);
            }
            frame.scopes.truncate(depth);
        }
        unreachable!("the checker requires an arm for every variant")
    }

    /// `select { ... }`: the token and the ends of the channels are computed in the order they
    /// are written, and each item sent that is not a local variable; then the fiber waits until
    /// an arm can go on (a random one of those that can, from the seed of the run), every
    /// channel has ended, or the token is cancelled, in that order (1987-2001).
    #[inline(never)]
    fn select_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Select { arms, token, awaited } = &expr.kind else { unreachable!() };
        let word = Span::new(expr.span.start, expr.span.start + if *awaited { "await select".len() } else { "select".len() });
        let source = match token {
            Some(token) => self.token(token, frame)?,
            None => None,
        };
        let told = token.is_some();
        // For each arm: the channel, whether it sends, the item computed when it starts.
        let mut ops: Vec<Option<SelectArmAt>> = Vec::new();
        for arm in arms {
            let Some(call) = arm.op.call() else {
                ops.push(None);
                continue;
            };
            let ExprKind::Method { recv, args, .. } = &call.kind else { unreachable!("the checker makes it a method of a channel") };
            let Value::Chan(end) = owned(self.expr(recv, frame)?) else { unreachable!("the checker calls these on an end of a channel") };
            let item = match &arm.op {
                SelectOp::Send { kept: false, .. } => Some(strip(self.expr(&args[0], frame)?)),
                _ => None,
            };
            ops.push(Some((end.chan.clone(), matches!(arm.op, SelectOp::Send { .. }), item)));
        }
        let channels: Vec<(Rc<Chan>, bool)> = ops.iter().flatten().map(|(chan, sends, _)| (chan.clone(), *sends)).collect();
        let chosen = loop {
            let ready: Vec<usize> = (0..arms.len()).filter(|at| ops[*at].as_ref().is_some_and(|(chan, sends, _)| chan.can(*sends))).collect();
            if !ready.is_empty() {
                let pick = {
                    let mut state = self.io.sched.lock();
                    let mut x = state.select_seed;
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    state.select_seed = x;
                    ready[(x % ready.len() as u64) as usize]
                };
                break pick;
            }
            if channels.iter().all(|(chan, sends)| chan.ended(*sends)) {
                break arms.iter().position(|arm| matches!(arm.op, SelectOp::Ended)).expect("the checker requires an `ended` arm");
            }
            if self.select_wait(&channels, source.as_ref(), told, word)? {
                break arms.iter().position(|arm| matches!(arm.op, SelectOp::Cancelled)).expect("the checker requires a `cancelled` arm with a token");
            }
        };
        // The arm chosen does its work; the items of the others end here.
        let depth = frame.scopes.len();
        frame.scopes.push(Scope::default());
        let mut dropped = false;
        for (at, op) in ops.iter_mut().enumerate() {
            let Some((chan, _, item)) = op else { continue };
            if at != chosen {
                if let Some(item) = item.take() {
                    drop(item);
                    dropped = true;
                }
                continue;
            }
            match &arms[at].op {
                SelectOp::Receive { name, .. } => {
                    let item = chan.items.borrow_mut().pop_front().expect("an arm chosen has an item");
                    match name.as_str() {
                        "_" => {
                            drop(item);
                            dropped = true;
                        }
                        _ => frame.declare(name, item),
                    }
                }
                SelectOp::Send { call, .. } => {
                    let item = match item.take() {
                        Some(item) => item,
                        None => {
                            let ExprKind::Method { args, .. } = &call.kind else { unreachable!("a method of a channel") };
                            strip(self.expr(&args[0], frame)?)
                        }
                    };
                    chan.items.borrow_mut().push_back(item);
                }
                SelectOp::Ended | SelectOp::Cancelled => unreachable!("an arm with a channel"),
            }
        }
        if dropped {
            self.disposals()?;
        }
        let arm = &arms[chosen];
        for stmt in &arm.body {
            match self.stmt(stmt, frame)? {
                Flow::Next => {}
                Flow::Break(label) => return Err(Unwind::Break(label)),
                Flow::Continue(label) => return Err(Unwind::Continue(label)),
                Flow::Return(value) => return Err(Unwind::Return(value)),
            }
        }
        let result = match &arm.value {
            Some(value) => self.expr(value, frame)?,
            None => Value::Void,
        };
        frame.scopes.truncate(depth);
        Ok(result)
    }

    /// This fiber waits until an arm of a `select` can go on, every channel of it has ended,
    /// or the token is cancelled: gives whether the token cut the wait short.
    fn select_wait(&mut self, channels: &[(Rc<Chan>, bool)], source: Option<&Rc<RefCell<Cancel>>>, told: bool, at: Span) -> Res<bool> {
        let cancelled = |this: &Self, source: Option<&Rc<RefCell<Cancel>>>| source.is_some_and(|source| source.borrow().cancelled) || (told && this.cut_now());
        if cancelled(self, source) {
            return Ok(true);
        }
        self.start_lazy()?;
        let wait = ChanWait { fiber: self.me, chan: channels[0].0.clone(), sends: channels[0].1, select: channels.to_vec(), told };
        if wait.ready() {
            return Ok(false);
        }
        if cancelled(self, source) {
            return Ok(true);
        }
        if let Some(source) = source {
            source.borrow_mut().waits.push(self.me);
        }
        self.io.sched.lock().chan_waits.push(wait);
        let waited = self.io.sched.block(self.me, at);
        if let Some(source) = source {
            source.borrow_mut().waits.retain(|fiber| *fiber != self.me);
        }
        let cut = {
            let mut state = self.io.sched.lock();
            state.chan_waits.retain(|wait| wait.fiber != self.me);
            state.cut.remove(&self.me)
        };
        waited?;
        Ok(cut)
    }

    #[inline(never)]
    fn await_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Await(inner) = &expr.kind else { unreachable!() };
        if let ExprKind::Call { name, args, callee: Callee::Plain, .. } = &inner.kind {
            if let Some(func) = self.funcs.get(name.as_str()).copied().filter(|func| func.is_async) {
                let values = self.values(args, frame)?;
                return self.call(func, None, values, inner.span);
            }
        }
        // `await x.load()` of an async method runs it here too.
        if let ExprKind::Method { recv, name, args, callee: Callee::Method { owner, this, whole }, .. } = &inner.kind {
            if self.methods[owner.as_str()][name.as_str()].is_async {
                return self.method_call(inner, recv, Some(owner), name, *this, *whole, args, frame, true);
            }
        }
        if let ExprKind::Call { args, callee: Callee::Static { owner, name }, .. } = &inner.kind {
            let func = self.methods[owner.as_str()][name.as_str()];
            if func.is_async {
                let values = self.values(args, frame)?;
                return self.call(func, None, values, inner.span);
            }
        }
        let Value::Task(task) = strip(self.expr(inner, frame)?) else { unreachable!("the checker lets only a task be awaited") };
        self.await_task(&task, expr.span)
    }

    #[inline(never)]
    fn call_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Call { name, args, callee, .. } = &expr.kind else { unreachable!() };
        match callee {
            // A function of the program: the call a deep recursion makes, kept apart from the
            // rest so that its frame stays small (choice 1823).
            Callee::Plain if !BUILT_IN_CALLS.contains(&name.as_str()) => self.call_plain(expr, name, args, frame),
            Callee::Static { owner, name } => {
                let func = self.methods[owner.as_str()][name.as_str()];
                let values = self.values(args, frame)?;
                self.call(func, None, values, expr.span)
            }
            _ => self.call_other(expr, frame),
        }
    }

    #[inline(never)]
    fn call_other(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Call { name, args, callee, .. } = &expr.kind else { unreachable!() };
        match callee {
            Callee::Cancel(CancelCall::New) => Ok(Value::Source(Rc::new(RefCell::new(Cancel::default())))),
            Callee::Group(GroupCall::New(limited), _) => {
                let limit = match limited {
                    true => {
                        let Value::Int(_, limit) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker makes the limit an `int`") };
                        if limit < 1 {
                            return Err(Diag::panic(expr.span, format!("`TaskGroup({limit})`: a group lets at least one task run")).into());
                        }
                        Some(limit as usize)
                    }
                    false => None,
                };
                Ok(Value::Group(Rc::new(RefCell::new(Group { tasks: Vec::new(), limit }))))
            }
            Callee::Value => {
                let Value::Func(target) = strip(frame.slot(name).borrow().clone()) else {
                    unreachable!("the checker only lets a function value be called")
                };
                let func = self.funcs[&*target];
                let values = self.values(args, frame)?;
                self.call(func, None, values, expr.span)
            }
            Callee::Extern => self.call_extern(name, args, expr, frame),
            Callee::Variadic(params) => {
                let ret = self.foreign[name].1.clone();
                self.call_c(None, &crate::ffi::variadic_key(name, params, &ret), params, &ret, args, expr, frame)
            }
            Callee::CValue(params) => {
                let target = raw_of(&strip(frame.slot(name).borrow().clone()));
                if target.addr == 0 {
                    return Err(Diag::panic(expr.span, format!("`{name}` is called, and it is a `CFunc` that is `null`")).into());
                }
                self.call_c(Some(target.addr), name, params, &expr.ty, args, expr, frame)
            }
            _ => self.call_expr(expr, name, args, frame),
        }
    }

    #[inline(never)]
    fn method_value(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let ExprKind::Method { recv, name, args, callee, .. } = &expr.kind else { unreachable!() };
        match callee {
            // `.clone()` made by the language: through a `T*`, the `T` is copied.
            // Where the value itself is a `T*` copied whole (a value of a type parameter, in a
            // copy of a generic function), nothing is looked through.
            Callee::Clone(ty) => {
                let mut value = strip(self.expr(recv, frame)?);
                let mut at = recv.ty.strip_borrow();
                while let (Value::Ptr(inner), Ty::Ptr(behind), true) = (&value, at, at != ty) {
                    let held = inner.borrow().clone();
                    value = strip(held);
                    at = behind;
                }
                self.cloned(&value, expr.span)
            }
            Callee::System(call) => self.system(*call, args, frame),
            Callee::Atomic { op, .. } => self.atomic(*op, Some(recv), args, expr.span, frame),
            Callee::Extern | Callee::Variadic(_) | Callee::Pointer => unreachable!("a function of C is called by its name, and `pointer()` is read by its call"),
            Callee::Typed(_) => unreachable!("the checker reads the types of a call and leaves none on it"),
            // `string.fromCString(p)`: the bytes up to the zero byte, copied and checked.
            Callee::FromCString => {
                let given = strip(self.expr(&args[0], frame)?);
                if let Value::CStr(text) = &given {
                    return Ok(text_of_utf8(text.as_bytes().to_vec()));
                }
                let pointer = raw_of(&given);
                if pointer.addr == 0 {
                    return Err(Diag::panic(expr.span, "`string.fromCString` is given a pointer that is `null`").into());
                }
                let length = match raw::text_length(pointer) {
                    Ok(length) => length,
                    Err(raw::Fault::Freed) => return Err(Diag::panic(expr.span, "`string.fromCString` reads raw memory after it was given back with `Memory.free`").into()),
                    Err(raw::Fault::Moved) => return Err(Diag::panic(expr.span, MOVED_NOTE.replace("{verb}", "read by `string.fromCString`")).into()),
                    Err(raw::Fault::Token) => return Err(Diag::panic(expr.span, "`string.fromCString` reads through the address `Memory.addressOf` gave, which in the interpreter names a value but is not where its bytes lie").into()),
                    Err(raw::Fault::Unknown) => return Err(Diag::panic(expr.span, "`string.fromCString` reads through a pointer made from a number that is no address the interpreter knows").into()),
                    Err(_) => return Err(Diag::panic(expr.span, "`string.fromCString` finds no zero byte before the end of the block").into()),
                };
                // SAFETY: `length` bytes lie at the pointer: in its block, or C said so.
                let bytes = unsafe { std::slice::from_raw_parts(pointer.addr as *const u8, length) }.to_vec();
                Ok(text_of_utf8(bytes))
            }
            // `CString.from(text)`: a zero byte inside is an error at its position.
            Callee::ToCString => {
                let Value::Str(text) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker gives `CString.from` a text") };
                Ok(match std::ffi::CString::new(text.as_bytes()) {
                    Ok(made) => ok(Value::CStr(Rc::new(made))),
                    Err(error) => failed(text_error(error.nul_position())),
                })
            }
            Callee::Static { owner, name } => {
                let func = self.methods[owner.as_str()][name.as_str()];
                let values = self.values(args, frame)?;
                match func.is_async {
                    true => self.start_async(func, None, values, expr.span),
                    false => self.call(func, None, values, expr.span),
                }
            }
            Callee::Method { owner, this, whole } => self.method_call(expr, recv, Some(owner), name, *this, *whole, args, frame, false),
            Callee::Interface { this, .. } => self.method_call(expr, recv, None, name, *this, false, args, frame, false),
            Callee::FieldValue(index) => {
                let Value::Struct(_, fields) = owned(self.place(recv, frame)?.borrow().clone()) else {
                    unreachable!("the checker only lets a field of a struct be called")
                };
                let Value::Func(target) = strip(fields[*index].borrow().clone()) else {
                    unreachable!("the checker only lets a function value be called")
                };
                let func = self.funcs[&*target];
                let values = self.values(args, frame)?;
                self.call(func, None, values, expr.span)
            }
            Callee::CFieldValue(index, params) => {
                let Value::Struct(_, fields) = owned(self.place(recv, frame)?.borrow().clone()) else {
                    unreachable!("the checker only lets a field of a struct be called")
                };
                let target = raw_of(&strip(fields[*index].borrow().clone()));
                if target.addr == 0 {
                    return Err(Diag::panic(expr.span, format!("`{name}` is called, and it is a `CFunc` that is `null`")).into());
                }
                self.call_c(Some(target.addr), name, params, &expr.ty, args, expr, frame)
            }
            Callee::Value | Callee::CValue(_) => unreachable!("a variable is called without a receiver"),
            Callee::Join => {
                let Value::Str(separator) = strip(self.expr(&args[0], frame)?) else {
                    unreachable!("the checker makes the separator text")
                };
                let Value::List(items) = owned(self.expr(&args[1], frame)?) else {
                    unreachable!("the checker makes the second argument a list")
                };
                let parts: Vec<String> = match items.is_bytes() {
                    true => items.values().iter().map(Value::format).collect(),
                    false => items.cells().iter().map(|item| item.borrow().format()).collect(),
                };
                Ok(Value::Str(parts.join(&separator).into()))
            }
            // `count` copies of the item, each a value of its own (1648).
            Callee::ListRepeat => {
                let value = self.expr(&args[0], frame)?;
                let count = self.int(&args[1], frame)?;
                let Ok(count) = usize::try_from(count) else {
                    return Err(Diag::panic(expr.span, format!("a list cannot have {count} items")).into());
                };
                let no_memory = || Unwind::from(Diag::panic(expr.span, format!("there is no memory for a list of {count} items")));
                if let Some(made) = Items::filled(&strip(value.clone()), count) {
                    return made.map(Value::List).ok_or_else(no_memory);
                }
                let mut cells = Vec::new();
                if cells.try_reserve_exact(count).is_err() {
                    return Err(no_memory());
                }
                cells.extend((0..count).map(|_| cell(fresh(&value))));
                Ok(Value::List(Items::of(cells)))
            }
            // An empty list with room for `count` items (1652).
            Callee::ListWithCapacity => {
                let count = self.int(&args[0], frame)?;
                let Ok(count) = usize::try_from(count) else {
                    return Err(Diag::panic(expr.span, format!("the capacity of a list cannot be negative: {count}")).into());
                };
                let no_memory = || Unwind::from(Diag::panic(expr.span, format!("there is no memory for a list of {count} items")));
                let item = items_in(&expr.ty).expect("the checker gives a list its type");
                Items::empty(item, count).map(Value::List).ok_or_else(no_memory)
            }
            Callee::WithCapacity => {
                let room = self.int(&args[0], frame)?;
                let Ok(room) = usize::try_from(room) else {
                    return Err(Diag::panic(expr.span, format!("the capacity of a text cannot be negative: {room}")).into());
                };
                let mut text = String::new();
                if text.try_reserve(room).is_err() {
                    return Err(Diag::panic(expr.span, format!("there is no memory for a text of {room} bytes")).into());
                }
                Ok(Value::Str(Rc::new(text)))
            }
            Callee::FromUtf8 => {
                let bytes = byte_values(&owned(self.expr(&args[0], frame)?));
                Ok(text_of_utf8(bytes))
            }
            Callee::FromValue(owner) => {
                let Value::Int(_, wanted) = owned(self.expr(&args[0], frame)?) else { unreachable!("the checker makes the argument an integer") };
                let decl = self.enums[owner.as_str()];
                // A set of flags: every bit of the number is a flag, or there is none.
                if decl.flags.is_some() {
                    let all = self.flag_bits(owner, expr.span)? as i128;
                    return Ok(match wanted & !all {
                        0 => Value::Enum(owner.as_str().into(), wanted as usize, Rc::new(Vec::new())),
                        _ => Value::Null,
                    });
                }
                for index in 0..decl.variants.len() {
                    if let Value::Int(_, number) = self.variant_number(owner, index, expr.span)? {
                        if number == wanted {
                            return Ok(Value::Enum(owner.as_str().into(), index, Rc::new(Vec::new())));
                        }
                    }
                }
                Ok(Value::Null)
            }
            // The bytes, laid where a value of the type lies.
            Callee::StructFromBytes(name) => {
                let cells = cells_of(&owned(self.expr(&args[0], frame)?));
                let ty = Ty::Struct(name.clone());
                let (size, _) = raw::layout(&ty, self.plain);
                if cells.len() != size {
                    let message = format!("`{}.fromBytes` reads {size} bytes, and it was given {}", crate::ast::short_name(name), cells.len());
                    return Err(Diag::panic(expr.span, message).into());
                }
                let bytes = byte_values(&Value::Slice(cells));
                Ok(load(bytes.as_ptr() as usize, &ty, self.plain, expr.span)?)
            }
            Callee::FloatFromBits(ty) => {
                let Value::Int(_, bits) = owned(self.expr(&args[0], frame)?) else { unreachable!("the checker makes the bits an integer") };
                Ok(Value::Float(
                    *ty,
                    match ty {
                        FloatTy::Float => float_from_bits(bits as u32),
                        FloatTy::Double => f64::from_bits(bits as u64),
                    },
                ))
            }
            // `ulong.fromLittleEndian(bytes)`: exactly as many bytes as the type takes.
            Callee::FromBytes { ty, big } => {
                let cells = cells_of(&owned(self.expr(&args[0], frame)?));
                let size = (ty.bits() / 8) as usize;
                if cells.len() != size {
                    let message = format!("`{}.{name}` reads {size} bytes, and it was given {}", ty.name(), cells.len());
                    return Err(Diag::panic(expr.span, message).into());
                }
                let mut bits: u128 = 0;
                for (at, byte) in byte_values(&Value::Slice(cells)).into_iter().enumerate() {
                    let shift = if *big { (size - 1 - at) * 8 } else { at * 8 };
                    bits |= (byte as u128) << shift;
                }
                Ok(Value::Int(*ty, ty.wrap(bits as i128)))
            }
            Callee::Parse(radix) => {
                let Value::Str(text) = strip(self.expr(&args[0], frame)?) else {
                    unreachable!("the checker makes the argument text")
                };
                let Ty::Result(ty, _) = &expr.ty else { unreachable!("`parse` gives a `Result`") };
                Ok(match parse_number(text.as_bytes(), ty, *radix) {
                    Ok(value) => ok(value),
                    Err(Some(position)) => failed(Value::Enum("std.NumberError".into(), 0, Rc::new(vec![cell(Value::Int(IntTy::Nint, position as i128))]))),
                    Err(None) => failed(Value::Enum("std.NumberError".into(), 1, Rc::new(Vec::new()))),
                })
            }
            Callee::Io(call) => self.io(*call, args, frame),
            Callee::Clock(ClockCall::OffsetAt) => {
                let Value::Int(_, seconds) = owned(self.expr(&args[0], frame)?) else { unreachable!("the checker gives `offsetAt` a `long`") };
                Ok(Value::Int(IntTy::Int, i128::from(local_offset(seconds as i64))))
            }
            Callee::Clock(ClockCall::WallSeconds) => Ok(Value::Int(IntTy::Long, clock(true).div_euclid(1_000_000_000))),
            Callee::Clock(call) => Ok(Value::Int(IntTy::Long, clock(*call == ClockCall::Wall))),
            Callee::Os(os) => Ok(Value::Bool(os.here())),
            Callee::ProcessorCount => Ok(Value::Int(IntTy::Nint, processor_count() as i128)),
            Callee::Entropy => {
                let cells = cells_of(&owned(self.expr(&args[0], frame)?));
                let mut bytes = vec![0u8; cells.len()];
                if !entropy(&mut bytes) {
                    return Err(Diag::panic(expr.span, "the system gave no random bytes").into());
                }
                cells.put_bytes(&bytes);
                Ok(Value::Void)
            }
            Callee::Memory(call) => self.memory(*call, args, expr.span, frame),
            Callee::Stream(StreamCall::Consume) => self.reader_consume(recv, &args[0], expr.span, frame),
            Callee::Stream(call) => self.stream(*call, recv, args, None, expr.span, frame),
            Callee::Net(call) => self.net(*call, recv, args, None, expr.span, frame),
            Callee::Chan(call, told) => self.chan(*call, *told, recv, args, expr.span, frame),
            Callee::Group(call, told) => self.group(*call, *told, recv, args, expr.span, frame),
            // Awaited where it is written: in the interpreter a fiber waits the same way
            // whether its task is async or not.
            Callee::ChanAsync(call, told) => {
                let value = self.chan(*call, *told, recv, args, expr.span, frame)?;
                Ok(self.ended_task(value, expr.span))
            }
            // Awaited where it is written: the wait is done here, and the task given has
            // ended.
            Callee::NetAsync(call) => {
                let given = match call {
                    NetCall::Connect | NetCall::UnixConnect | NetCall::Receive | NetCall::Send | NetCall::SendPieces => 1,
                    NetCall::Accept | NetCall::Bind | NetCall::UnixBind | NetCall::Port | NetCall::Reader => 0,
                };
                let value = self.net(*call, recv, &args[..given], args.get(given), expr.span, frame)?;
                Ok(self.ended_task(value, expr.span))
            }
            // `Task.run(work, x)`: the task runs when it is waited for.
            Callee::TaskRun => {
                let Value::Func(name) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker lets `Task.run` start only a function") };
                let values = self.values(&args[1..], frame)?;
                let bounded = bounded_now() || self.grouping == Some(expr.span);
                let task = Rc::new(RefCell::new(Task { state: TaskState::Lazy(name, values), started: expr.span, waiters: Vec::new(), fiber: None, bounded }));
                self.started.push(task.clone());
                let mut state = self.io.sched.lock();
                // Those that have run, or are gone, are let go of now and then.
                if state.lazy.len() >= 64 {
                    state.lazy.retain(|task| task.upgrade().is_some_and(|task| matches!(task.borrow().state, TaskState::Lazy(..))));
                }
                state.lazy.push(Rc::downgrade(&task));
                drop(state);
                Ok(Value::Task(task))
            }
            Callee::Delay(told) => {
                let Value::Int(_, ms) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker lets `Task.delay` take an `int`") };
                let token = match told {
                    true => Some(self.token(&args[1], frame)?),
                    false => None,
                };
                self.delay(ms, token, expr.span)
            }
            Callee::Cancel(CancelCall::After) => {
                let Value::Int(_, ms) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker makes the time an `int`") };
                self.source_after(ms, expr.span)
            }
            Callee::Cancel(CancelCall::Linked) => {
                let parent = self.token(&args[0], frame)?;
                let source = Rc::new(RefCell::new(Cancel::default()));
                if let Some(parent) = parent {
                    let mut parent = parent.borrow_mut();
                    if parent.cancelled {
                        source.borrow_mut().cancelled = true;
                    } else {
                        if parent.linked.len() >= 64 && parent.linked.len().is_power_of_two() {
                            parent.linked.retain(|child| child.strong_count() > 0);
                        }
                        parent.linked.push(Rc::downgrade(&source));
                    }
                }
                Ok(Value::Source(source))
            }
            Callee::Cancel(CancelCall::CancelAfter) => {
                let Value::Source(source) = owned(self.expr(recv, frame)?) else { unreachable!("the checker calls it on a source") };
                let Value::Int(_, ms) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker makes the time an `int`") };
                if ms < 0 {
                    return Err(Diag::panic(expr.span, format!("`cancelAfter({ms})`: a time is not negative")).into());
                }
                self.cancel_after(&source, ms);
                Ok(Value::Void)
            }
            Callee::Cancel(call) => {
                let source = match owned(self.expr(recv, frame)?) {
                    Value::Source(source) => Some(source),
                    Value::Token(source) => source,
                    _ => unreachable!("the checker calls these on a source or a token"),
                };
                let is_cancelled = source.as_ref().is_some_and(|source| source.borrow().cancelled);
                Ok(match call {
                    CancelCall::Cancel => {
                        let source = source.expect("a source");
                        let mut state = self.io.sched.lock();
                        Sched::cancel(&mut state, &source);
                        Value::Void
                    }
                    CancelCall::Token | CancelCall::Clone => Value::Token(source),
                    CancelCall::IsCancelled => Value::Bool(is_cancelled),
                    CancelCall::CanBeCancelled => Value::Bool(source.is_some()),
                    CancelCall::Check if is_cancelled => failed(cancelled()),
                    CancelCall::Check => ok(Value::Void),
                    CancelCall::New | CancelCall::After | CancelCall::Linked | CancelCall::CancelAfter => unreachable!("handled above"),
                })
            }
            // Input and output in the interpreter is done when it is called, so the task
            // has ended when it is given; a token is looked at before the work.
            Callee::IoAsync(call) => {
                let mut values = self.values(args, frame)?;
                let params = match call {
                    IoCall::ReadText | IoCall::ReadBytes | IoCall::Open | IoCall::OpenRegular | IoCall::Create | IoCall::OpenAppend | IoCall::OpenWrite | IoCall::OpenUpdate => 1,
                    IoCall::WriteText | IoCall::WriteBytes | IoCall::AppendText => 2,
                };
                let source = match values.len() > params {
                    true => match owned(values.pop().expect("a token")) {
                        Value::Token(source) => source,
                        _ => unreachable!("the checker makes it a token"),
                    },
                    false => None,
                };
                // So is a task let go by an exit with an error (1692).
                let value = match source.is_some_and(|source| source.borrow().cancelled) || self.cut_now() {
                    true => failed(io_cancelled()),
                    false => self.io_values(*call, values)?,
                };
                Ok(self.ended_task(value, expr.span))
            }
            // The calls of the file system as a task (1871) are done here when they are called,
            // as `File.readTextAsync` is; a token is looked at before the work.
            Callee::SystemAsync(call) => {
                let params = match call {
                    SystemCall::Move
                    | SystemCall::Replace
                    | SystemCall::Copy
                    | SystemCall::Status
                    | SystemCall::LinkStatus
                    | SystemCall::CreateLink
                    | SystemCall::CreateHardLink
                    | SystemCall::SetPermissions
                    | SystemCall::MapRead
                    | SystemCall::WatchStart
                    | SystemCall::RootOpen
                    | SystemCall::RootMake => 2,
                    SystemCall::List | SystemCall::RootReader | SystemCall::RootWriter | SystemCall::RootRemove => 3,
                    SystemCall::RootStatus | SystemCall::RootList => 4,
                    _ => 1,
                };
                let source = match args.get(params) {
                    Some(token) => match owned(self.expr(token, frame)?) {
                        Value::Token(source) => source,
                        _ => unreachable!("the checker makes it a token"),
                    },
                    None => None,
                };
                let value = match source.is_some_and(|source| source.borrow().cancelled) || self.cut_now() {
                    true => {
                        for arg in &args[..params] {
                            self.expr(arg, frame)?;
                        }
                        failed(io_cancelled())
                    }
                    false => self.system(*call, &args[..params], frame)?,
                };
                Ok(self.ended_task(value, expr.span))
            }
            // A writer's async methods do the work of the methods without `Async`; the
            // block that the compiled code writes on a thread of its own is written here.
            Callee::StreamAsync(call) => {
                let given = if matches!(call, StreamCall::ReadText | StreamCall::Flush | StreamCall::Close | StreamCall::Fill | StreamCall::SyncData | StreamCall::Sync | StreamCall::Unlock) { 0 } else { 1 };
                let token = args.get(given);
                // The input that can make the program wait, and the end of a pipe of another
                // program, are waited for outside the run.
                let stream = owned(self.expr(recv, frame)?);
                if matches!(call, StreamCall::ReadLine | StreamCall::ReadLineBytes | StreamCall::ReadText | StreamCall::ReadBytes | StreamCall::ReadSome | StreamCall::Fill) {
                    let reader = match &stream {
                        Value::Reader(reader) if (reader.borrow().is_stdin() && self.io.input.borrow().waits) || reader.borrow().pipe.is_some() => Some(reader.clone()),
                        _ => None,
                    };
                    if let Some(reader) = reader {
                        self.input_held(&reader, *call == StreamCall::Fill, expr.span)?;
                        let base = self.input_base(&reader);
                        if let Some(cancelled) = self.input_wait(&reader, *call, &args[..given], token, expr.span, frame)? {
                            return Ok(self.ended_task(cancelled, expr.span));
                        }
                        if *call == StreamCall::Fill {
                            self.input_held(&reader, true, expr.span)?;
                            let value = self.reader_fill(&reader, base, None, expr.span)?;
                            return Ok(self.ended_task(value, expr.span));
                        }
                    }
                }
                let value = self.stream_call(*call, stream, recv, &args[..given], token, true, expr.span, frame)?;
                Ok(self.ended_task(value, expr.span))
            }
            Callee::Wait => {
                let Value::Task(task) = strip(self.expr(recv, frame)?) else { unreachable!("the checker lets only a task be waited for") };
                self.await_task(&task, expr.span)
            }
            // `Task.whenAll(tasks)` and `Task.whenAny(ref tasks)` are awaited where they are
            // written: the wait is done here, and the task given has ended.
            Callee::WhenAll => {
                let Value::List(list) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker gives `Task.whenAll` a list") };
                let gives = !matches!(&expr.ty, Ty::Task(result) if **result == Ty::Void);
                self.when_all(&list, gives, expr.span)
            }
            Callee::WhenAny => {
                let Value::List(list) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker gives `Task.whenAny` a list") };
                self.when_any(&list, expr.span)
            }
            // `x.makeUnique()`: what `x` points to, lent as `ref` when `x` is its only owner and
            // nothing looks at it; otherwise a copy, which `x` then owns alone.
            Callee::Plain if name == "makeUnique" => {
                let slot = behind_borrows(self.place(recv, frame)?);
                let held = match &*slot.borrow() {
                    Value::Shared(held) => held.clone(),
                    _ => unreachable!("the checker lets `makeUnique` be called on a `shared` value only"),
                };
                // The place holds one owner and `held` is the other; the list of the values
                // alive (`LIVE`, for the leak report) is the one looker.
                if Rc::strong_count(&held) == 2 && Rc::weak_count(&held) == 1 {
                    return Ok(Value::Borrow(held.value.clone()));
                }
                let value = held.value.borrow().clone();
                let copy = self.cloned(&value, expr.span)?;
                let fresh = Held::new(copy, false, expr.span);
                let lent = fresh.value.clone();
                *slot.borrow_mut() = Value::Shared(fresh);
                Ok(Value::Borrow(lent))
            }
            Callee::Take => {
                let slot = behind_borrows(self.place(recv, frame)?);
                Ok(slot.replace(Value::Null))
            }
            Callee::Replace => {
                let slot = behind_borrows(self.place(recv, frame)?);
                let new = self.expr(&args[0], frame)?;
                Ok(slot.replace(new))
            }
            // `text.write(x)` and `text.clear()` change the text where it is. A text that
            // nothing else holds grows in place; one that is shared is copied first.
            Callee::Plain if matches!(name.as_str(), "write" | "clear") && is_text_behind(&recv.ty) => {
                let mut slot = self.place(recv, frame)?;
                loop {
                    let inner = match &*slot.borrow() {
                        Value::Borrow(inner) | Value::Ptr(inner) => inner.clone(),
                        _ => break,
                    };
                    slot = inner;
                }
                let added = match args.first() {
                    Some(arg) => {
                        let value = self.expr(arg, frame)?;
                        self.show(&value, false, arg.span)?
                    }
                    None => String::new(),
                };
                let mut value = slot.borrow_mut();
                let Value::Str(text) = &mut *value else { unreachable!("the checker makes the receiver a text") };
                let text = Rc::make_mut(text);
                if name == "clear" {
                    text.clear();
                }
                text.push_str(&added);
                Ok(Value::Void)
            }
            // `.clone()` of a `shared` value: one more owner.
            Callee::Plain if name == "clone" && matches!(recv.ty.strip_borrow(), Ty::Shared(..)) => Ok(strip(self.expr(recv, frame)?)),
            Callee::Plain => {
                // An array that is put in order is the one in its place, not a copy of it.
                let mark = self.guards.len();
                // `Data.length()` of a const array of 64 MB is not a copy of it first (#45).
                let looks = matches!(name.as_str(), "length" | "get") && matches!(recv.ty.strip_borrow(), Ty::Array(..));
                let recv_expr = recv;
                let recv = match (recv.is_place() && (looks || matches!(name.as_str(), "sort" | "sortBy" | "reverse" | "copyFrom"))) || (looks && matches!(recv.kind, ExprKind::Const(_))) {
                    true => owned(self.place(recv, frame)?.borrow().clone()),
                    false => owned(self.expr(recv, frame)?),
                };
                // A collection with no name lives until its statement ends, with what it holds
                // (choice 2348); what a method takes out of it is taken out of this one.
                if !recv_expr.is_place() && matches!(recv, Value::List(_) | Value::Map(_) | Value::Set(_) | Value::Array(_)) {
                    frame.temps.push(cell(recv.clone()));
                }
                let lent = self.guards.len();
                if let Value::Lines(lines) = &recv {
                    return Ok(self.next_line(lines, expr.span)?.unwrap_or(Value::Null));
                }
                // `f.write(x)` inside a `format` method.
                if let Value::Formatter(written) = &recv {
                    let value = self.expr(&args[0], frame)?;
                    let text = self.show(&value, false, args[0].span)?;
                    written.borrow_mut().push_str(&text);
                    return Ok(Value::Void);
                }
                let mut values = Vec::new();
                for arg in args {
                    values.push(strip(self.expr(arg, frame)?));
                }
                self.change_reserved(mark..lent)?;
                // The order of a named function (2438-2440), on a list, an array or a slice.
                if matches!(name.as_str(), "sortBy" | "binarySearchBy" | "lowerBoundBy" | "upperBoundBy") {
                    let func = &args[args.len() - 1];
                    let (Ty::Func(params, _), Some(item)) = (func.ty.strip_borrow(), items_in(&recv_expr.ty)) else {
                        unreachable!("the checker gives these a function and items")
                    };
                    let Value::Func(target) = &values[values.len() - 1] else { unreachable!("a function value") };
                    let by = By { func: self.funcs[&**target], lend: [params[0] != *item, matches!(params[1], Ty::Read(_))] };
                    return self.by_method(recv, name, values, &by, expr.span);
                }
                // The items given are read before any is written over, as C's `memmove`.
                if name == "copyFrom" {
                    let into = cells_of(&recv);
                    let from = cells_of(&values[0]);
                    if from.len() != into.len() {
                        return Err(Diag::panic(expr.span, format!("`copyFrom` is given {} item(s) to copy over {}", from.len(), into.len()))
                            .note("the two have the same length: copy over a window of as many, `xs[a..a + n].copyFrom(ys)`")
                            .into());
                    }
                    // Bytes over bytes of the same kind are copied as they are.
                    if let Some((kind, given)) = from.bytes(|kind, bytes| (kind, bytes.to_vec())) {
                        let copied = into.bytes_mut(|of, bytes| {
                            let same = of == kind;
                            if same {
                                bytes.copy_from_slice(&given);
                            }
                            same
                        });
                        if copied == Some(true) {
                            return Ok(Value::Void);
                        }
                    }
                    let given: Vec<Value> = (0..from.len()).map(|at| fresh(&from.get(at).expect("an item in range"))).collect();
                    for (at, value) in given.into_iter().enumerate() {
                        into.set(at, value);
                    }
                    return Ok(Value::Void);
                }
                // An array or a slice keeps its cells, which are those of its owner; the
                // values move between them.
                if let (Value::Array(cells) | Value::Slice(cells), "sort" | "reverse") = (&recv, name.as_str()) {
                    if name == "reverse" && cells.is_bytes() {
                        cells.reverse();
                        return Ok(Value::Void);
                    }
                    if name == "sort" && cells.sort_bytes() {
                        return Ok(Value::Void);
                    }
                    let order = match name.as_str() {
                        "sort" => {
                            let held = cells.cells().clone();
                            self.sorted(held, expr.span)?
                        }
                        _ => cells.cells().iter().rev().cloned().collect(),
                    };
                    let values: Vec<Value> = order.iter().map(|item| item.borrow().clone()).collect();
                    for (item, value) in cells.cells().iter().zip(values) {
                        *item.borrow_mut() = value;
                    }
                    return Ok(Value::Void);
                }
                // The length and an item of an array or a slice are read where they are: a
                // list made of a million cells for each `data.length()` of a loop made
                // hashing a megabyte take most of a minute.
                match (&recv, name.as_str(), values.as_slice()) {
                    (Value::Array(cells) | Value::Slice(cells), "length", []) => return Ok(Value::Int(IntTy::Nint, cells.len() as i128)),
                    (Value::Bytes(_, start, end), "length", []) => return Ok(Value::Int(IntTy::Nint, (end - start) as i128)),
                    (Value::Bytes(text, start, end), "get", [Value::Int(_, at)]) => {
                        let byte = usize::try_from(*at).ok().and_then(|at| text.as_bytes()[*start..*end].get(at).copied());
                        return Ok(byte.map_or(Value::Null, |byte| Value::Borrow(byte_cell(byte))));
                    }
                    (Value::Array(cells) | Value::Slice(cells), "get", [Value::Int(_, at)]) if cells.is_bytes() => {
                        return Ok(usize::try_from(*at).ok().and_then(|at| cells.get(at)).map_or(Value::Null, |item| Value::Borrow(cell(item))));
                    }
                    (Value::Array(cells) | Value::Slice(cells), "get", [Value::Int(_, at)]) => {
                        return Ok(usize::try_from(*at).ok().and_then(|at| cells.cells().get(at).cloned()).map_or(Value::Null, Value::Borrow));
                    }
                    // A run of bytes looked for in bytes (choice 1843); a single byte is an item.
                    (_, "indexOf", [part]) if matches!(args[0].ty.strip_borrow(), Ty::Slice(of) if **of == Ty::Int(IntTy::Byte)) => {
                        let found = find_bytes(&byte_values(&recv), &byte_values(part), false);
                        return Ok(found.map_or(Value::Null, |at| Value::Int(IntTy::Nint, at as i128)));
                    }
                    _ => {}
                }
                let recv = as_list(recv);
                if matches!(recv, Value::List(_) | Value::Map(_) | Value::Set(_)) {
                    return self.collection_method(recv, name, values, expr.span);
                }
                // A separator that is empty would split nowhere and everywhere.
                if let (Value::Str(_), "split", [Value::Str(separator)]) = (&recv, name.as_str(), values.as_slice()) {
                    if separator.is_empty() {
                        return Err(Diag::panic(expr.span, "the separator of `split` is empty")
                            .hint("the characters, one after the other: `text.chars()`")
                            .into());
                    }
                }
                // Nothing to look for, or a number of times that is no number of times.
                match (&recv, name.as_str(), values.as_slice()) {
                    (Value::Str(_), "replaceAll", [Value::Str(old), _]) if old.is_empty() => {
                        return Err(Diag::panic(expr.span, "the text that `replaceAll` looks for is empty").into());
                    }
                    (Value::Str(text), "repeat", [Value::Int(_, times)]) => {
                        if *times < 0 {
                            return Err(Diag::panic(expr.span, format!("a text cannot be repeated {times} times")).into());
                        }
                        // As in compiled code, a text too big for the memory stops the program
                        // with a panic instead of aborting it.
                        let size = (text.len() as i128).checked_mul(*times).filter(|size| *size <= isize::MAX as i128);
                        let mut repeated = String::new();
                        if size.is_none_or(|size| repeated.try_reserve_exact(size as usize).is_err()) {
                            return Err(Diag::panic(expr.span, format!("there is no memory for a text of {} bytes repeated {times} times", text.len())).into());
                        }
                        // Nothing is written of an empty text or of no times, however many times
                        // are asked; and the bytes written so far are copied after themselves,
                        // as compiled code does (`sg_repeat`), where each time was written alone.
                        let size = size.map_or(0, |size| size as usize);
                        if size > 0 {
                            repeated.push_str(text);
                        }
                        while repeated.len() < size {
                            let part = repeated.len().min(size - repeated.len());
                            repeated.extend_from_within(..part);
                        }
                        return Ok(Value::Str(repeated.into()));
                    }
                    // `(byte)block`: the number of the variant.
                    (Value::Enum(owner, index, _), crate::check::NUMBER_OF, []) => {
                        // A set of flags is its bits already.
                        return match self.enums[&**owner] {
                            EnumDecl { flags: Some(_), numbers: Some((ty, _)), .. } => Ok(Value::Int(*ty, *index as i128)),
                            _ => self.variant_number(owner, *index, expr.span),
                        };
                    }
                    // The bit of a flag with none written: the one after the highest of the
                    // flags above it.
                    (Value::Int(ty, above), crate::check::NEXT_FLAG, []) => {
                        let next = 1i128 << (128 - above.leading_zeros());
                        if !ty.fits(next) {
                            return Err(Diag::error(expr.span, format!("no bit of {} is left for this flag", ty.name()))
                                .note(format!("{} has {} bits, and the flags above have the highest", ty.name(), ty.bits()))
                                .into());
                        }
                        return Ok(Value::Int(*ty, next));
                    }
                    // `e.path()`: the first path the error names, or `null` (choice 2444).
                    (Value::Enum(owner, index, fields), "path", []) if &**owner == "std.IoError" => {
                        return Ok(io_paths(fields, *index).into_iter().next().map_or(Value::Null, |path| Value::Str(Rc::new(path))));
                    }
                    // `int.MinValue.abs()` overflows, as `-x` does.
                    (Value::Int(ty, value), "abs", []) => {
                        if !ty.fits(value.abs()) {
                            let unsigned = ty.unsigned().name();
                            return Err(Diag::panic(expr.span, format!("overflow: the absolute value of {value} does not fit in {}", ty.name()))
                                .hint(format!("`tryAbs` gives `null` instead, `wrappingAbs` wraps around, and `unsignedAbs` gives a `{unsigned}`"))
                                .into());
                        }
                        return Ok(Value::Int(*ty, value.abs()));
                    }
                    // The ends of `clamp` in the wrong order, or one that is `NaN`.
                    (Value::Int(ty, value), "clamp", [Value::Int(_, low), Value::Int(_, high)]) => {
                        if low > high {
                            return Err(Diag::panic(expr.span, format!("`clamp`: the low end {low} is above the high end {high}")).into());
                        }
                        return Ok(Value::Int(*ty, *value.max(low).min(high)));
                    }
                    (Value::Float(ty, value), "clamp", [Value::Float(_, low), Value::Float(_, high)]) => {
                        if low.is_nan() || high.is_nan() {
                            let which = if low.is_nan() { "low" } else { "high" };
                            return Err(Diag::panic(expr.span, format!("`clamp`: the {which} end is NaN")).into());
                        }
                        if low > high {
                            let (low, high) = (show_float(*low, *ty), show_float(*high, *ty));
                            return Err(Diag::panic(expr.span, format!("`clamp`: the low end {low} is above the high end {high}")).into());
                        }
                        let Value::Float(_, above) = float_method2(*ty, *value, "max", *low) else { unreachable!("a number") };
                        return Ok(float_method2(*ty, above, "min", *high));
                    }
                    // The bits of an integer; a power of two that does not fit, and the log2 of 0, panic.
                    (Value::Int(ty, value), _, _) if crate::check::BIT_METHODS.contains(&name.as_str()) => {
                        let count = match values.as_slice() {
                            [Value::Int(_, count)] => *count,
                            _ => 0,
                        };
                        return int_bits(*ty, *value, name, count).map_err(|message| Diag::panic(expr.span, message).into());
                    }
                    _ => {}
                }
                Ok(method(recv, name, values))
            }
        }
    }

    /// The `shared` values made since `first` that are still alive when a program or a test
    /// (`what`) ends: nothing outside them owns them any more, so they hold each other up.
    fn leaked(&self, first: usize, what: &str) -> Option<Diag> {
        let mut alive: Vec<(usize, Rc<Held>, Span)> = LIVE.with(|live| {
            let live = live.borrow();
            live.held.iter().filter(|(id, _)| **id > first).filter_map(|(id, (held, made))| held.upgrade().map(|held| (*id, held, *made))).collect()
        });
        if alive.is_empty() {
            return None;
        }
        alive.sort_by_key(|(id, _, _)| *id);
        let ids: Vec<usize> = alive.iter().map(|(id, _, _)| *id).collect();
        // The values of one type made at one place are counted together, the most first.
        let mut groups: Vec<(String, Span, usize)> = Vec::new();
        for (_, held, made) in &alive {
            let name = kind_name(&held.value.borrow());
            match groups.iter_mut().find(|(other, at, _)| *other == name && at == made) {
                Some(group) => group.2 += 1,
                None => groups.push((name, *made, 1)),
            }
        }
        groups.sort_by_key(|group| std::cmp::Reverse(group.2));
        // The first field found that owns one of the others; a field that holds one value (a
        // child's `parent`) before one that holds many (the parent's `children`), as compiled
        // code finds it (`sg_kind`, choice 1401).
        let many = |value: &Value| matches!(value, Value::List(_) | Value::Map(_) | Value::Set(_) | Value::Array(_));
        let mut through = None;
        for rank in [false, true] {
            through = alive.iter().find_map(|(_, held, _)| {
                let Value::Struct(name, fields) = &*held.value.borrow() else { return None };
                let decl = self.structs.get(name.as_ref())?;
                let at = fields.iter().position(|field| many(&field.borrow()) == rank && owns_any(&field.borrow(), &ids))?;
                Some((format!("{}.{}", short_name(name), decl.fields[at].name), &decl.fields[at].ty))
            });
            if through.is_some() {
                break;
            }
        }
        let count = alive.len();
        let plural = if count == 1 { "value" } else { "values" };
        let msg = match &through {
            Some((field, _)) if count == 1 => format!("{what} ended with 1 `shared` value still alive, which holds itself through `{field}`"),
            Some((field, _)) => format!("{what} ended with {count} `shared` {plural} still alive, which hold each other through `{field}`"),
            None => format!("{what} ended with {count} `shared` {plural} still alive"),
        };
        let (name, made, many) = &groups[0];
        let mut diag = Diag::leak(*made, msg).note(format!("{many} x `{name}`, made here:"));
        if let Some((name, made, many)) = groups.get(1) {
            diag = diag.related(*made, format!("{many} x `{name}`, made here"));
        }
        if groups.len() > 2 {
            let rest: usize = groups[2..].iter().map(|(_, _, many)| many).sum();
            diag = diag.note(format!("and {rest} more, made elsewhere"));
        }
        diag = match through {
            Some((_, written)) => {
                // The field's type with its aliases spelled out and `weak` for `shared`.
                let mut text = self.src[written.span.start..written.span.end].to_string();
                for (alias, target) in &self.aliases {
                    let short = short_name(alias);
                    let spelled = &self.src[target.span.start..target.span.end];
                    text = replace_word(&text, short, spelled);
                }
                match text.contains("shared ") {
                    true => diag.hint(format!("the side that does not own is `weak`: `{}`", text.replace("shared ", "weak "))),
                    false => diag.hint("the side that does not own is `weak`"),
                }
            }
            None => diag.hint("one of the values that hold each other should look at the other with `weak`"),
        };
        Some(diag)
    }

    /// Reaches what a `shared checked` value holds: checks the access against the borrows of
    /// it in progress, and records a borrow that goes on after it.
    fn open(&mut self, value: &Value, how: Opening, holder: &Expr) -> Res<()> {
        let Some(held) = held_of(value) else { return Ok(()) };
        let Some(lock) = &held.lock else { return Ok(()) };
        let changing = matches!(how, Opening::Change | Opening::LendChange);
        let what = {
            let mut ty = &holder.ty;
            while let Ty::Read(inner) | Ty::Ref(inner) | Ty::Shared(inner, _) = ty {
                ty = inner;
            }
            short_name(&ty.to_string()).to_string()
        };
        let conflict = {
            let lock = lock.borrow();
            match (lock.write, lock.reads.last()) {
                (Some(at), _) => Some((at, "changed", "it is being changed from here")),
                (None, Some(at)) if changing => Some((*at, "read", "it is being read from here")),
                _ => None,
            }
        };
        if let Some((at, doing, there)) = conflict {
            let verb = if changing { "changed" } else { "read" };
            return Err(Diag::panic(holder.span, format!("this `{what}` is being {doing}, so it cannot be {verb} here"))
                .related(at, there)
                .note("a `shared checked` value is lent to one that changes it or to any number that read it, not both at once")
                .into());
        }
        let write = how == Opening::LendChange;
        match how {
            Opening::Lend | Opening::Reserve | Opening::LendChange => {
                let mut lock = lock.borrow_mut();
                match write {
                    true => lock.write = Some(holder.span),
                    false => lock.reads.push(holder.span),
                }
            }
            Opening::Look | Opening::Change => return Ok(()),
        }
        self.guards.push(Guard { held, write, reserved: how == Opening::Reserve, span: holder.span, what });
        Ok(())
    }

    /// The receiver of a method that changes it was lent to read while the arguments were
    /// computed; now it is lent to change, if nothing else looks at it.
    fn change_reserved(&mut self, lent: std::ops::Range<usize>) -> Res<()> {
        for at in lent {
            let guard = &mut self.guards[at];
            if !guard.reserved {
                continue;
            }
            let Some(lock) = &guard.held.lock else { continue };
            let mut lock = lock.borrow_mut();
            if let Some(mine) = lock.reads.iter().rposition(|span| *span == guard.span) {
                lock.reads.remove(mine);
            }
            if let Some(other) = lock.write.or(lock.reads.last().copied()) {
                let doing = if lock.write.is_some() { "changed" } else { "read" };
                lock.reads.push(guard.span);
                return Err(Diag::panic(guard.span, format!("this `{}` is being {doing}, so it cannot be changed here", guard.what))
                    .related(other, format!("it is being {doing} from here"))
                    .note("a `shared checked` value is lent to one that changes it or to any number that read it, not both at once")
                    .into());
            }
            lock.write = Some(guard.span);
            guard.write = true;
            guard.reserved = false;
        }
        Ok(())
    }

    /// A call of a function of C. Each argument goes into a slot as the C type it is. A borrow
    /// and the items of `buffer.pointer()` are copied into memory of their own, where C can
    /// reach them, and copied back after the call: C may have written them.
    fn call_extern(&mut self, name: &str, args: &'a [Expr], expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let (params, ret) = &self.foreign[name];
        let (params, ret) = (params.clone(), ret.clone());
        self.call_c(None, name, &params, &ret, args, expr, frame)
    }

    /// A call of C: of the function of C named `name`, or, with `through`, of the function at
    /// that address (a `CFunc`).
    #[allow(clippy::too_many_arguments)]
    fn call_c(&mut self, through: Option<usize>, name: &str, params: &[Ty], ret: &Ty, args: &'a [Expr], expr: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let (params, ret) = (params.to_vec(), ret.clone());
        // A struct C gives back is written into room whose address follows the arguments.
        let returned_struct = matches!(ret, Ty::Struct(_) | Ty::Vector(..)).then(|| {
            let (size, align) = raw::layout(&ret, self.plain);
            raw::Scratch::new(size, align)
        });
        let mut slots: Vec<crate::ffi::Slot> = vec![0; args.len() + usize::from(returned_struct.is_some())];
        if let Some(room) = &returned_struct {
            slots[args.len()] = room.addr() as crate::ffi::Slot;
        }
        // Memory lent for the call: where it is, what lies there, and the cells to write back.
        let mut lent: Vec<(raw::Scratch, Ty, Vec<Cell>)> = Vec::new();
        // Items kept as their bytes, lent as a copy of those bytes: the copy, the kind and the
        // number of the items, and the store to write them back into.
        let mut lent_bytes: Vec<(raw::Scratch, Kind, usize, Rc<Items>)> = Vec::new();
        for ((arg, param), slot) in args.iter().zip(&params).zip(slots.iter_mut()) {
            let at = (slot as *mut crate::ffi::Slot).cast::<u8>();
            let pointer_of = |inner: &'a Expr| match &inner.kind {
                ExprKind::Method { recv, callee: Callee::Pointer, .. } => Some(&**recv),
                _ => None,
            };
            let buffer = match &arg.kind {
                ExprKind::RawCast { expr: inner, .. } => pointer_of(inner),
                _ => pointer_of(arg),
            };
            if let Some(recv) = buffer {
                let holder = self.place(recv, frame)?;
                let items = cells_of(&owned(holder.borrow().clone()));
                let Ty::Raw(item) = &arg_pointer_type(arg) else { unreachable!("`pointer()` gives a raw pointer") };
                let item = (**item).clone();
                let (size, align) = raw::layout(&item, self.plain);
                // Items kept as their bytes are those C reads: they are copied as they are, and
                // the store is not made cells.
                if let Some(kind) = Kind::of(&item) {
                    let copied = items.bytes(|of, bytes| {
                        (of == kind).then(|| {
                            let scratch = raw::Scratch::new(bytes.len(), align);
                            // SAFETY: the scratch holds as many bytes, and is memory of its own.
                            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), scratch.addr() as *mut u8, bytes.len()) };
                            (scratch, bytes.len() / size)
                        })
                    });
                    if let Some(Some((scratch, count))) = copied {
                        // SAFETY: a slot holds eight bytes, and an address takes as many.
                        unsafe { at.cast::<usize>().write(scratch.addr()) };
                        lent_bytes.push((scratch, kind, count, items));
                        continue;
                    }
                }
                let scratch = raw::Scratch::new(items.len() * size, align);
                for (position, held) in items.cells().iter().enumerate() {
                    store(scratch.addr() + position * size, &item, &held.borrow(), self.plain);
                }
                // SAFETY: a slot holds eight bytes, and an address takes as many.
                unsafe { at.cast::<usize>().write(scratch.addr()) };
                lent.push((scratch, item, items.cells().to_vec()));
                continue;
            }
            let value = self.expr(arg, frame)?;
            // SAFETY: a slot holds eight bytes, and each value below takes at most as many.
            unsafe {
                match param {
                    Ty::Int(int) => raw::write_int(at as usize, *int, match strip(value) {
                        Value::Int(_, number) => number,
                        _ => unreachable!("the checker gives an integer"),
                    }),
                    Ty::Float(_) | Ty::Bool | Ty::Raw(_) | Ty::CFunc(..) => store(at as usize, param, &value, self.plain),
                    // A struct or a vector given by value is copied out for C, which may change its copy.
                    Ty::Struct(_) | Ty::Vector(..) => {
                        let (size, align) = raw::layout(param, self.plain);
                        let scratch = raw::Scratch::new(size, align);
                        store(scratch.addr(), param, &strip(value), self.plain);
                        at.cast::<usize>().write(scratch.addr());
                        lent.push((scratch, param.clone(), Vec::new()));
                    }
                    Ty::Read(inner) | Ty::Ref(inner) => {
                        // A const is lent as its value (`read Fixed`, #45): only read.
                        let target = match value {
                            Value::Borrow(target) => behind_borrows(target),
                            value => cell(value),
                        };
                        if **inner == Ty::CString {
                            let Value::CStr(text) = &*target.borrow() else { unreachable!("the checker gives a `CString`") };
                            at.cast::<usize>().write(text.as_ptr() as usize);
                            continue;
                        }
                        let (size, align) = raw::layout(inner, self.plain);
                        let scratch = raw::Scratch::new(size, align);
                        store(scratch.addr(), inner, &target.borrow(), self.plain);
                        at.cast::<usize>().write(scratch.addr());
                        // What C was lent to read is not written back.
                        let back = if matches!(param, Ty::Ref(_)) { vec![target] } else { Vec::new() };
                        lent.push((scratch, (**inner).clone(), back));
                    }
                    other => unreachable!("the checker lets a C function take no `{other}`"),
                }
            }
        }
        let mut addresses: Vec<*mut std::ffi::c_void> = slots.iter_mut().map(|slot| (slot as *mut crate::ffi::Slot).cast::<std::ffi::c_void>()).collect();
        let mut returned: crate::ffi::Slot = 0;
        let mut errno = self.errno;
        let io = self.io;
        // What the program printed comes before what C writes into its `stdout`, which is given
        // on when the call returns (as compiled code has them, 1545).
        self.flush_out()?;
        // C may call an `export` function back, which this interpreter runs: from here until
        // the call returns, nothing of it is touched but through `ENTERED`.
        windows_out(self.plain);
        let left = self.c_leave(expr.span)?;
        let left_before = LEFT.with(|cell| cell.replace(left));
        let me: *mut Self = self;
        let before = ENTERED.with(|entered| entered.replace(me.cast()));
        let room = (&mut returned as *mut crate::ffi::Slot).cast::<std::ffi::c_void>();
        // SAFETY: the wrapper reads as many slots as the function takes, each as the C type it
        // was declared with, and writes at most eight bytes into `returned`. What the function
        // of C does is the program's to answer for: it is called inside `unsafe`.
        unsafe {
            match through {
                None => io.ffi.wrapper(name)(addresses.as_mut_ptr(), room, errno.as_mut_ptr()),
                Some(address) => io.ffi.through(&crate::ffi::through_key(&params, &ret))(address as *mut std::ffi::c_void, addresses.as_mut_ptr(), room, errno.as_mut_ptr()),
            }
        }
        ENTERED.with(|entered| entered.set(before));
        c_stdio_flush();
        let left = LEFT.with(|cell| cell.replace(left_before));
        self.c_back(left)?;
        windows_in(self.plain, expr.span)?;
        self.errno = errno;
        for (scratch, kind, count, items) in &lent_bytes {
            let size = kind.size();
            // SAFETY: the scratch holds the bytes of `count` items, which C may have written.
            let given = unsafe { std::slice::from_raw_parts(scratch.addr() as *const u8, count * size) };
            // A `bool` or a `char` C wrote is checked as one read from raw memory is: the items
            // before a wrong one are written back, and that one panics.
            let item = match kind {
                Kind::Bool => Some(Ty::Bool),
                Kind::Char => Some(Ty::Char),
                _ => None,
            };
            let mut good = *count;
            if let Some(item) = &item {
                if let Some(wrong) = given.chunks_exact(size).position(|bytes| load(bytes.as_ptr() as usize, item, self.plain, expr.span).is_err()) {
                    good = wrong;
                }
            }
            if !items.put_items(*kind, &given[..good * size]) {
                for (position, bytes) in given[..good * size].chunks_exact(size).enumerate().take(items.there()) {
                    items.set(position, kind.read(bytes));
                }
            }
            if let Some(item) = item.filter(|_| good < *count) {
                load(scratch.addr() + good * size, &item, self.plain, expr.span)?;
            }
        }
        for (scratch, item, cells) in &lent {
            let (size, _) = raw::layout(item, self.plain);
            for (position, held) in cells.iter().enumerate() {
                let value = load(scratch.addr() + position * size, item, self.plain, expr.span)?;
                *held.borrow_mut() = value;
            }
        }
        let at = (&returned as *const crate::ffi::Slot).cast::<u8>() as usize;
        Ok(match &ret {
            Ty::Void => Value::Void,
            Ty::Struct(_) | Ty::Vector(..) => load(returned_struct.as_ref().expect("room for the struct").addr(), &ret, self.plain, expr.span)?,
            Ty::Int(int) => Value::Int(*int, unsafe { raw::read_int(at, *int) }),
            other => load(at, other, self.plain, expr.span)?,
        })
    }

    /// The address of a place in raw memory and the type of what lies there. The item of raw
    /// memory it is in was checked to lie in a live block (`verb` says whether it is read or
    /// written, for the panic).
    fn raw_place(&mut self, expr: &'a Expr, verb: &str, frame: &mut Frame) -> Res<RawSpot> {
        match &expr.kind {
            ExprKind::Index { recv, index, kind: IndexKind::Raw, .. } => {
                let base = raw_of(&strip(self.expr(recv, frame)?));
                let at = self.int(index, frame)?;
                let (size, _) = raw::layout(&expr.ty, self.plain);
                let item = base.offset(at.wrapping_mul(size as i128));
                self.reach(item, 1, &expr.ty, verb, expr.span)?;
                Ok(RawSpot { at: item, ty: expr.ty.clone(), bits: None })
            }
            ExprKind::Field { recv, index, .. } => {
                let RawSpot { at: base, ty, .. } = self.raw_place(recv, verb, frame)?;
                let Ty::Struct(name) = &ty else { unreachable!("a field in raw memory is a field of a struct") };
                Ok(match raw::places(name, self.plain)[*index] {
                    raw::Place::Bytes(at) => RawSpot { at: base.offset(at as i128), ty: expr.ty.clone(), bits: None },
                    raw::Place::Bits { at, width } => RawSpot { at: base, ty: expr.ty.clone(), bits: Some((at, width)) },
                })
            }
            ExprKind::Index { recv, index, .. } => {
                let RawSpot { at: base, ty, .. } = self.raw_place(recv, verb, frame)?;
                let Ty::Array(item, length) = &ty else { unreachable!("an item in raw memory is an item of an array") };
                let at = match from_end(index) {
                    Some(count) => {
                        let count = self.int(count, frame)?;
                        if count < 1 || count > *length as i128 {
                            return Err(from_end_panic(expr.span, count, *length as i128, false).into());
                        }
                        *length as i128 - count
                    }
                    None => self.int(index, frame)?,
                };
                if at < 0 || at >= *length as i128 {
                    return Err(Diag::panic(expr.span, format!("index {at} is out of range: the length is {length}")).into());
                }
                let (size, _) = raw::layout(item, self.plain);
                Ok(RawSpot { at: base.offset(at * size as i128), ty: (**item).clone(), bits: None })
            }
            _ => unreachable!("the checker found a place in raw memory"),
        }
    }

    /// The union a field is reached in, when it is one.
    fn union_of(&self, recv: &Expr) -> Option<String> {
        struct_name(&recv.ty).filter(|name| self.plain.get(*name).is_some_and(|plain| plain.union)).map(str::to_string)
    }

    /// Whether `size` bytes of raw memory, a `ty`, can be read or written at `at`; a panic
    /// that says why not.
    fn reach(&self, at: RawPtr, count: usize, ty: &Ty, verb: &str, span: Span) -> Res<()> {
        self.reach_unaligned(at, count, ty, verb, span)?;
        let (_, align) = raw::layout(ty, self.plain);
        if !at.addr.is_multiple_of(align) {
            let off = at.addr % align;
            return Err(Diag::panic(span, format!("raw memory is reached {off} byte(s) past a multiple of {align}, the alignment of `{ty}`: `Memory.readUnaligned` and `Memory.writeUnaligned` reach it there")).into());
        }
        Ok(())
    }

    /// As `reach`, without the test of the alignment. What the program wrote into the windows of
    /// `Memory.viewRef` goes to the memory first.
    fn reach_unaligned(&self, at: RawPtr, count: usize, ty: &Ty, verb: &str, span: Span) -> Res<()> {
        windows_out(self.plain);
        let (size, _) = raw::layout(ty, self.plain);
        let why = match raw::check(at, count.saturating_mul(size)) {
            Ok(()) => return Ok(()),
            Err(raw::Fault::Null) => format!("raw memory is {verb} through a pointer that is `null`"),
            Err(raw::Fault::Freed) => format!("raw memory is {verb} after it was given back with `Memory.free`"),
            Err(raw::Fault::Moved) => {
                return Err(Diag::panic(span, MOVED_NOTE.replace("{verb}", verb)).note("the pointer `Memory.reallocate` gave reaches the items; a pointer from before reaches nothing, also when the block stayed where it was").into());
            }
            Err(raw::Fault::Token) => {
                return Err(Diag::panic(span, format!("raw memory is {verb} through the address `Memory.addressOf` gave, which in the interpreter names the value but is not where its bytes lie"))
                    .hint(format!("lend the value at the address with a cast: `unsafe (ref {ty})...` or `unsafe (read {ty})...`"))
                    .into());
            }
            Err(raw::Fault::Unknown) => {
                return Err(Diag::panic(span, format!("raw memory is {verb} through a pointer made from a number that is no address the interpreter knows"))
                    .note("a pointer made from a number reaches what the pointer made into that number reached, or the block of `Memory.allocate` it lies in; compiled code reaches whatever lies at the address")
                    .into());
            }
            Err(raw::Fault::Outside { at, block }) if size > 0 => {
                let first = at.div_euclid(size as i128);
                let items = match count {
                    1 => format!("item {first}"),
                    _ => format!("items {first} to {}", first + count as i128 - 1),
                };
                format!("raw memory is {verb} outside its block: {items}, where the block holds {} items of `{ty}`", block / size)
            }
            Err(raw::Fault::Outside { at, block }) => format!("raw memory is {verb} outside its block: byte {at}, where the block holds {block} bytes"),
        };
        Err(Diag::panic(span, why).into())
    }

    /// `Memory.free(p)` and `Memory.copy(source, target, count)`.
    fn memory(&mut self, call: MemoryCall, args: &'a [Expr], span: Span, frame: &mut Frame) -> Res<Value> {
        match call {
            // On Linux and macOS the system's last error is `errno` too; on Windows it is
            // `GetLastError`, kept beside it.
            MemoryCall::Errno => Ok(Value::Int(IntTy::Int, self.errno[0] as i128)),
            // Each item becomes the value that zero bytes are for its type.
            MemoryCall::ZeroSecurely => {
                let Ty::Ref(slice) = &args[0].ty else { unreachable!("the checker gives `zeroSecurely` a `ref T[]`") };
                let Ty::Slice(item) = &**slice else { unreachable!("the checker gives `zeroSecurely` a `ref T[]`") };
                let cells = cells_of(&owned(self.expr(&args[0], frame)?));
                // Zero bytes are the zero of every kind kept as bytes.
                if cells.bytes_mut(|_, bytes| bytes.fill(0)).is_some() {
                    return Ok(Value::Void);
                }
                let (size, _) = raw::layout(item, self.plain);
                let zeros = vec![0u64; size.div_ceil(8).max(1)];
                let zero = load(zeros.as_ptr() as usize, item, self.plain, span)?;
                for slot in cells.cells().iter() {
                    *slot.borrow_mut() = zero.clone();
                }
                Ok(Value::Void)
            }
            MemoryCall::LastError => Ok(Value::Int(IntTy::Int, self.errno[LAST_ERROR] as i128)),
            MemoryCall::SetErrno => {
                self.errno[0] = self.int(&args[0], frame)? as i32;
                Ok(Value::Void)
            }
            MemoryCall::SetLastError => {
                self.errno[LAST_ERROR] = self.int(&args[0], frame)? as i32;
                Ok(Value::Void)
            }
            // The address of the cell of the value, kept with its type for `(ref T)data`.
            MemoryCall::AddressOf => {
                let ExprKind::Borrow { expr: place, .. } = &args[0].kind else { unreachable!("the checker gives `Memory.addressOf` a borrow") };
                let held = behind_borrows(self.place(place, frame)?);
                let addr = Rc::as_ptr(&held) as usize;
                ADDRESSES.with(|given| given.borrow_mut().insert(addr, (Rc::downgrade(&held), place.ty.strip_borrow().clone())));
                // It names the value; its bytes do not lie there (#45).
                Ok(Value::Raw(RawPtr { addr, block: Some(raw::TOKEN) }))
            }
            // The items are read once, into cells of their own: the window only reads, and
            // what lies there is the program's to keep still while it looks (`unsafe`).
            MemoryCall::View => {
                let at = raw_of(&strip(self.expr(&args[0], frame)?));
                let count = self.int(&args[1], frame)?;
                if count < 0 {
                    return Err(Diag::panic(span, format!("`Memory.view` is given a count below 0: {count}")).into());
                }
                let Ty::Raw(item) = args[0].ty.strip_borrow() else { unreachable!("the checker gives `Memory.view` a raw pointer") };
                let count = usize::try_from(count).unwrap_or(usize::MAX);
                if count == 0 {
                    return Ok(Value::Slice(Items::of(Vec::new())));
                }
                if at.addr == 0 {
                    return Err(Diag::panic(span, format!("`Memory.view` is given `null` and a count of {count}")).into());
                }
                self.reach(at, count, item, "read", span)?;
                let (size, _) = raw::layout(item, self.plain);
                let mut values = Vec::with_capacity(count);
                for position in 0..count {
                    values.push(load(at.addr + position * size, item, self.plain, span)?);
                }
                Ok(Value::Slice(Items::of_values(values)))
            }
            // A window that writes: cells of its own, kept in step with the memory (`Window`).
            MemoryCall::ViewRef => {
                let at = raw_of(&strip(self.expr(&args[0], frame)?));
                let count = self.int(&args[1], frame)?;
                if count < 0 {
                    return Err(Diag::panic(span, format!("`Memory.viewRef` is given a count below 0: {count}")).into());
                }
                let Ty::Raw(item) = args[0].ty.strip_borrow() else { unreachable!("the checker gives `Memory.viewRef` a raw pointer") };
                let count = usize::try_from(count).unwrap_or(usize::MAX);
                if count == 0 {
                    return Ok(Value::Slice(Items::of(Vec::new())));
                }
                if at.addr == 0 {
                    return Err(Diag::panic(span, format!("`Memory.viewRef` is given `null` and a count of {count}")).into());
                }
                self.reach(at, count, item, "written", span)?;
                let (size, _) = raw::layout(item, self.plain);
                let mut cells = Vec::with_capacity(count);
                let mut written = Vec::with_capacity(count * size);
                for position in 0..count {
                    let value = load(at.addr + position * size, item, self.plain, span)?;
                    written.extend(bytes_of(&value, item, self.plain));
                    cells.push(cell(value));
                }
                let items = Items::of(cells);
                let window = Window { items: items.clone(), at, item: (**item).clone(), memory: bytes_at(at.addr, count * size), cells: written };
                WINDOWS.with(|windows| windows.borrow_mut().push(window));
                Ok(Value::Slice(items))
            }
            // A place in raw memory is read and written where it lies, each time it is
            // written: the interpreter leaves nothing out, so a volatile access is any access.
            MemoryCall::ReadVolatile => self.expr(&args[0], frame),
            MemoryCall::WriteVolatile => {
                let new = strip(self.expr(&args[1], frame)?);
                let spot = self.raw_place(&args[0], "written", frame)?;
                spot.write(&new, self.plain);
                windows_in(self.plain, span)?;
                Ok(Value::Void)
            }
            MemoryCall::ReadUnaligned => {
                let at = raw_of(&strip(self.expr(&args[0], frame)?));
                let Ty::Raw(item) = args[0].ty.strip_borrow() else { unreachable!("the checker gives `Memory.readUnaligned` a raw pointer") };
                self.reach_unaligned(at, 1, item, "read", span)?;
                Ok(load(at.addr, item, self.plain, span)?)
            }
            MemoryCall::WriteUnaligned => {
                let at = raw_of(&strip(self.expr(&args[0], frame)?));
                let value = self.expr(&args[1], frame)?;
                let Ty::Raw(item) = args[0].ty.strip_borrow() else { unreachable!("the checker gives `Memory.writeUnaligned` a raw pointer") };
                self.reach_unaligned(at, 1, item, "written", span)?;
                store(at.addr, item, &value, self.plain);
                windows_in(self.plain, span)?;
                Ok(Value::Void)
            }
            // A number that is no code of the system's, below 0, is kept as it is.
            MemoryCall::IoErrorOf | MemoryCall::IoErrorOfErrno => Ok(io_cause(None, Some(self.int(&args[0], frame)? as i32))),
            MemoryCall::Free => {
                let pointer = raw_of(&strip(self.expr(&args[0], frame)?));
                let Ty::Raw(item) = args[0].ty.strip_borrow() else { unreachable!("the checker gives `Memory.free` a raw pointer") };
                let align = if **item == Ty::Void { 1 } else { raw::layout(item, self.plain).1 };
                windows_out(self.plain);
                match raw::free(pointer, align) {
                    Ok(()) => Ok(Value::Void),
                    Err(why) => Err(Diag::panic(span, free_error("Memory.free", why, args[0].ty.strip_borrow())).into()),
                }
            }
            MemoryCall::Reallocate => {
                let pointer = raw_of(&strip(self.expr(&args[0], frame)?));
                let old = self.int(&args[1], frame)?;
                let new = self.int(&args[2], frame)?;
                for count in [old, new] {
                    if count < 0 {
                        return Err(Diag::panic(span, format!("`Memory.reallocate` is given a count below 0: {count}")).into());
                    }
                }
                let ty = args[0].ty.strip_borrow();
                let Ty::Raw(item) = ty else { unreachable!("the checker gives `Memory.reallocate` a raw pointer") };
                let (size, align) = raw::layout(item, self.plain);
                // What the program wrote into a window of `Memory.viewRef` goes to the memory first.
                windows_out(self.plain);
                let (old, new) = (usize::try_from(old).unwrap_or(usize::MAX), usize::try_from(new).unwrap_or(usize::MAX));
                let why = match raw::reallocate(pointer, old, new, size, align) {
                    Ok(pointer) => return Ok(Value::Raw(pointer)),
                    Err(raw::ReallocError::Free(why)) => free_error("Memory.reallocate", why, ty),
                    Err(raw::ReallocError::Null) => format!("`Memory.reallocate` is given `null` and an old count of {old}: `null` holds no items"),
                    Err(raw::ReallocError::Count { had }) => match had.checked_div(size) {
                        Some(items) if had % size == 0 => format!("`Memory.reallocate` is told the block holds {old} items of `{item}`, and it holds {items}"),
                        _ => format!("`Memory.reallocate` is told the block holds {old} items of `{item}`, and it holds {had} bytes"),
                    },
                    Err(raw::ReallocError::Alloc(raw::AllocError::TooLarge)) => format!("`Memory.reallocate` is asked for more memory than an address can count: {new} items of `{item}`"),
                    Err(raw::ReallocError::Alloc(raw::AllocError::OutOfMemory)) => format!("`Memory.reallocate` found no memory for {new} items of `{item}`"),
                };
                Err(Diag::panic(span, why).into())
            }
            MemoryCall::Copy => {
                let source = raw_of(&strip(self.expr(&args[0], frame)?));
                let target = raw_of(&strip(self.expr(&args[1], frame)?));
                let count = self.int(&args[2], frame)?;
                if count < 0 {
                    return Err(Diag::panic(span, format!("`Memory.copy` is given a count below 0: {count}")).into());
                }
                if count == 0 {
                    return Ok(Value::Void);
                }
                let Ty::Raw(item) = args[0].ty.strip_borrow() else { unreachable!("the checker gives `Memory.copy` raw pointers") };
                let (size, _) = raw::layout(item, self.plain);
                let count = usize::try_from(count).unwrap_or(usize::MAX);
                let bytes = count.saturating_mul(size);
                self.reach(source, count, item, "read", span)?;
                self.reach(target, count, item, "written", span)?;
                // SAFETY: both ranges lie in live blocks, or came from outside under `unsafe`.
                unsafe { raw::copy(source.addr, target.addr, bytes) };
                windows_in(self.plain, span)?;
                Ok(Value::Void)
            }
        }
    }

    fn int(&mut self, expr: &'a Expr, frame: &mut Frame) -> Res<i128> {
        match strip(self.expr(expr, frame)?) {
            Value::Int(_, value) => Ok(value),
            _ => unreachable!("the checker makes an index an integer"),
        }
    }

    fn values(&mut self, args: &'a [Expr], frame: &mut Frame) -> Res<Vec<Value>> {
        let mut values = Vec::new();
        for arg in args {
            values.push(self.expr(arg, frame)?);
        }
        Ok(values)
    }

    #[inline(never)]
    fn call_expr(&mut self, expr: &'a Expr, name: &str, args: &'a [Expr], frame: &mut Frame) -> Res<Value> {
        match name {
            "print" => {
                let value = self.expr(&args[0], frame)?;
                let text = self.show(&value, false, args[0].span)?;
                self.write_line(&text)?;
                Ok(Value::Void)
            }
            "printError" => {
                let value = self.expr(&args[0], frame)?;
                let text = self.show(&value, false, args[0].span)?;
                // What was printed before comes first, as it does on a terminal. Nothing can
                // be told when the standard error cannot be written, so that is not an error;
                // but a pipe whose reader is gone ends the program as one of `print` does
                // (1601), on a system that has `SIGPIPE`.
                if self.in_test {
                    let mut written = self.io.test_err.borrow_mut();
                    written.push_str(&text);
                    written.push('\n');
                    return Ok(Value::Void);
                }
                self.flush_out()?;
                // The line is one write, as compiled code makes it: lines that several programs
                // write into one file at once do not mix.
                let mut line = text;
                line.push('\n');
                let written = self.io.world.borrow_mut().err.write_all(line.as_bytes());
                match written {
                    Err(error) if cfg!(unix) && error.kind() == std::io::ErrorKind::BrokenPipe => Err(output_failed(error)),
                    _ => Ok(Value::Void),
                }
            }
            "panic" => {
                let text = strip(self.expr(&args[0], frame)?).format();
                Err(Diag::panic(expr.span, text).as_written().into())
            }
            "exit" => {
                let code = self.int(&args[0], frame)? as u8;
                if self.in_test {
                    return Err(Diag::panic(expr.span, format!("`exit({code})` in a test: a test cannot end the program")).into());
                }
                ending();
                Err(Unwind::Stop(Box::new(Stop::Exit(code))))
            }
            "assert" => self.assert(expr, &args[0], frame),
            // `swap(ref a, ref b)`: both places first, then the values exchanged; one item given
            // twice is left as it is (choices 2334, 2335).
            "swap" => {
                let (a, b) = (self.expr(&args[0], frame)?, self.expr(&args[1], frame)?);
                let (Value::Borrow(a), Value::Borrow(b)) = (a, b) else { unreachable!("the checker gives `swap` two `ref` borrows") };
                if !Rc::ptr_eq(&a, &b) {
                    a.swap(&b);
                }
                Ok(Value::Void)
            }
            "same" => match (strip(self.expr(&args[0], frame)?), strip(self.expr(&args[1], frame)?)) {
                (Value::Shared(a), Value::Shared(b)) => Ok(Value::Bool(Rc::ptr_eq(&a, &b))),
                _ => unreachable!("the checker lets `same` take only two `shared` values"),
            },
            _ => self.call_plain(expr, name, args, frame),
        }
    }

    /// A call of a function of the program, or of an `async` one, which starts it.
    fn call_plain(&mut self, expr: &'a Expr, name: &str, args: &'a [Expr], frame: &mut Frame) -> Res<Value> {
        let func = self.funcs[name];
        let values = self.values(args, frame)?;
        match func.is_async {
            true => self.start_async(func, None, values, expr.span),
            false => self.call(func, None, values, expr.span),
        }
    }

    /// On failure writes the expression text and, for a comparison, the value of both sides.
    fn assert(&mut self, call: &'a Expr, cond: &'a Expr, frame: &mut Frame) -> Res<Value> {
        let text = &self.src[cond.span.start..cond.span.end];
        let failed = |sides: Option<(String, String)>| {
            let mut diag = Diag::panic(call.span, format!("assert failed: {text}")).as_written();
            if let Some((left, right)) = sides {
                diag = diag.note(format!("left:  {left}")).note(format!("right: {right}"));
            }
            Unwind::from(diag)
        };
        match &cond.kind {
            ExprKind::Binary(op, left, right) if op.is_comparison() => {
                let left = strip(self.expr(left, frame)?);
                let right = strip(self.expr(right, frame)?);
                match self.binary(*op, left.clone(), right.clone(), cond.span)? {
                    Value::Bool(true) => Ok(Value::Void),
                    _ => {
                        // A struct or an enum is written the way `print` would write it.
                        let mut shown = Vec::new();
                        for side in [&left, &right] {
                            shown.push(match owned(side.clone()) {
                                Value::Struct(..) | Value::Enum(..) | Value::List(_) | Value::Set(_) | Value::Map(_) | Value::Array(_) | Value::Slice(_) | Value::Bytes(..) => self.show(side, true, cond.span)?,
                                _ => side.debug(),
                            });
                        }
                        let right = shown.pop().expect("two sides");
                        Err(failed(Some((shown.pop().expect("two sides"), right))))
                    }
                }
            }
            _ if self.condition(cond, frame)? => Ok(Value::Void),
            _ => Err(failed(None)),
        }
    }

    /// How a value is written as text. A struct with a `format` method of its own writes
    /// itself; any other struct or enum is written field by field. `inside`: the value is
    /// part of another one, where text is quoted to keep the parts apart.
    ///
    /// The parts are written with a list of what is left to write, not by recursion, so that
    /// a value however deep is written (choice 1820); each is taken out of its place when its
    /// turn comes, as the recursion took it.
    fn show(&mut self, value: &Value, inside: bool, span: Span) -> Res<String> {
        let mut out = String::new();
        let mut left = vec![Writing::Value(value.clone(), inside)];
        while let Some(next) = left.pop() {
            let (value, inside) = match next {
                Writing::Text(text) => {
                    out.push_str(text);
                    continue;
                }
                Writing::Value(value, inside) => (value, inside),
                Writing::Part(part) => (part.borrow().clone(), true),
            };
            match value {
                Value::Ptr(inner) | Value::Borrow(inner) => left.push(Writing::Value(inner.borrow().clone(), inside)),
                Value::Shared(held) => left.push(Writing::Value(held.value.borrow().clone(), inside)),
                Value::Array(_) | Value::Slice(_) | Value::Bytes(..) => left.push(Writing::Value(as_list(value), inside)),
                Value::Str(text) if inside => out.push_str(&crate::plain::quoted(&text)),
                Value::Char(value) if inside => out.push_str(&quoted_char(value)),
                Value::Null => out.push_str("null"),
                Value::Void => {}
                // `(1, "one")`: the items in their order (choice 2748); names of items are the
                // checker's alone (2760).
                Value::Struct(ref name, ref fields) if &**name == TUPLE => {
                    out.push('(');
                    left.push(Writing::Text(")"));
                    for (at, part) in fields.iter().enumerate().rev() {
                        left.push(Writing::Part(part.clone()));
                        if at > 0 {
                            left.push(Writing::Text(", "));
                        }
                    }
                }
                Value::Struct(ref name, ref fields) => {
                    if let Some(text) = self.own_format(name, &value, span)? {
                        out.push_str(&text);
                        continue;
                    }
                    // A struct without fields is written by its name alone, as in Rust; one made
                    // of a generic struct by the name of that struct, without its types (2829).
                    out.push_str(short_name(crate::types::base_name(name)));
                    if fields.is_empty() {
                        continue;
                    }
                    let decl = self.structs[&**name];
                    out.push_str(" { ");
                    left.push(Writing::Text(" }"));
                    for (at, (field, part)) in decl.fields.iter().zip(fields.iter()).enumerate().rev() {
                        left.push(Writing::Part(part.clone()));
                        left.push(Writing::Text(" = "));
                        left.push(Writing::Text(&field.name));
                        if at > 0 {
                            left.push(Writing::Text(", "));
                        }
                    }
                }
                Value::Enum(ref name, index, ref fields) => {
                    if let Some(text) = self.own_format(name, &value, span)? {
                        out.push_str(&text);
                        continue;
                    }
                    // An `IoError` is a sentence (1537): `not found`, `invalid text at byte 812`.
                    if &**name == "std.IoError" {
                        // `nope.txt: not found`, `a.txt -> b.txt: already exists` (2443, 2446).
                        let paths = io_paths(fields, index);
                        if !paths.is_empty() {
                            // A path is a name from outside: what of it is not seen or drives
                            // the terminal is written by its code (2649).
                            out.push_str(&paths.iter().map(|path| crate::plain::line(path)).collect::<Vec<_>>().join(" -> "));
                            out.push_str(": ");
                        }
                        out.push_str(crate::check::IO_ERROR_TEXTS[index]);
                        if let 4 | 5 = index {
                            left.extend(fields.iter().take(1).rev().cloned().map(Writing::Part));
                        }
                        continue;
                    }
                    // A set of flags: the names of its flags, each one bit, as `|` would join
                    // them, and `none` for the set with no flag (choice 2720).
                    if &**name != "Result" && self.enums[&**name].flags.is_some() {
                        let numbers = self.flag_numbers(name, span)?;
                        let names = self.enums[&**name].variants.iter().zip(numbers).filter(|(_, number)| number.is_power_of_two() && index & number != 0).map(|(variant, _)| variant.name.as_str());
                        let names: Vec<&str> = names.collect();
                        out.push_str(&if names.is_empty() { "none".to_string() } else { names.join(" | ") });
                        continue;
                    }
                    out.push_str(match &**name {
                        "Result" => ["Ok", "Error"][index],
                        _ => self.enums[&**name].variants[index].name.as_str(),
                    });
                    if !fields.is_empty() {
                        out.push('(');
                        left.push(Writing::Text(")"));
                        left.extend(between(fields.iter().cloned(), ", "));
                    }
                }
                // `[1, 2]`, `{"x": 10}`, `{1, 2}`
                Value::List(items) => {
                    out.push('[');
                    left.push(Writing::Text("]"));
                    match items.is_bytes() {
                        true => left.extend(between(items.values().into_iter().map(cell), ", ")),
                        false => left.extend(between(items.cells().iter().cloned(), ", ")),
                    }
                }
                Value::Set(items) => {
                    out.push('{');
                    left.push(Writing::Text("}"));
                    left.extend(between(items.borrow().values().cloned().map(cell), ", "));
                }
                Value::Map(entries) => {
                    out.push('{');
                    left.push(Writing::Text("}"));
                    let entries = entries.borrow();
                    for (at, (key, item)) in entries.values().enumerate().rev() {
                        left.push(Writing::Part(item.clone()));
                        left.push(Writing::Text(": "));
                        left.push(Writing::Value(key.clone(), true));
                        if at > 0 {
                            left.push(Writing::Text(", "));
                        }
                    }
                }
                Value::Formatter(_) => unreachable!("the checker does not let a `Formatter` be written"),
                other => out.push_str(&other.format()),
            }
        }
        Ok(out)
    }

    /// An operator on two values. On a struct or an enum `==` is `equals` and `<` is `compare`.
    fn binary(&mut self, op: BinOp, left: Value, right: Value, span: Span) -> Res<Value> {
        use std::cmp::Ordering;
        // The bytes of two texts are compared where they are.
        let (left, right) = (owned(left), owned(right));
        if let (Value::Bytes(a, a_start, a_end), Value::Bytes(b, b_start, b_end), BinOp::Eq | BinOp::Ne) = (&left, &right, op) {
            let same = a.as_bytes()[*a_start..*a_end] == b.as_bytes()[*b_start..*b_end];
            return Ok(Value::Bool(same == (op == BinOp::Eq)));
        }
        let (left, right) = (as_list(left), as_list(right));
        let by_method = |value: &Value| matches!(value, Value::Struct(..) | Value::Enum(..) | Value::List(_) | Value::Set(_) | Value::Map(_));
        // A `T?` that is `null` on a side (choice 2131): equal only to another `null`.
        let null_side = matches!(left, Value::Null) || matches!(right, Value::Null);
        if (!by_method(&left) && !null_side) || matches!(op, BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor) {
            return Ok(binary(op, left, right, span)?);
        }
        Ok(Value::Bool(match op {
            BinOp::Eq => self.equal(&left, &right, span)?,
            BinOp::Ne => !self.equal(&left, &right, span)?,
            _ => {
                let ordering = self.compare(&left, &right, span)?;
                match op {
                    BinOp::Lt => ordering == Ordering::Less,
                    BinOp::Le => ordering != Ordering::Greater,
                    BinOp::Gt => ordering == Ordering::Greater,
                    _ => ordering != Ordering::Less,
                }
            }
        }))
    }

    /// The text a struct or an enum writes with its own `format`, if it wrote one.
    fn own_format(&mut self, name: &str, value: &Value, span: Span) -> Res<Option<String>> {
        let Some(format) = self.methods.get(name).and_then(|methods| methods.get("format")).copied() else { return Ok(None) };
        let written = Rc::new(RefCell::new(String::new()));
        let this = Value::Borrow(cell(value.clone()));
        let formatter = Value::Borrow(cell(Value::Formatter(written.clone())));
        self.call(format, Some(this), vec![formatter], span)?;
        let text = written.borrow().clone();
        Ok(Some(text))
    }

    /// The method of a struct or an enum that `==`, `<`, `indexOf` or `sort` runs, if the
    /// type wrote its own: called with both values lent.
    fn compared(&mut self, method: &str, left: &Value, right: &Value, span: Span) -> Res<Option<Value>> {
        let (Value::Struct(name, _) | Value::Enum(name, ..)) = left else { return Ok(None) };
        let Some(func) = self.methods.get(&**name).and_then(|methods| methods.get(method)).copied() else { return Ok(None) };
        let this = Value::Borrow(cell(left.clone()));
        let other = Value::Borrow(cell(right.clone()));
        self.call(func, Some(this), vec![other], span).map(Some)
    }

    /// `.clone()` made by the language (choice 1818): a type's own `clone` where it writes one, else
    /// a copy of every part that owns; a `shared` value is one more owner of what it points to, a
    /// `weak` one one more looker. The parts are copied with a list of the values being made,
    /// not by recursion, so that a value however deep is copied (choice 1820); each part is
    /// taken out of its place when its turn comes, and a type's own `clone` is called in the
    /// order the recursion called it.
    fn cloned(&mut self, value: &Value, span: Span) -> Res<Value> {
        let mut making: Vec<Copying> = Vec::new();
        let mut next = value.clone();
        loop {
            let mut made = match self.copy_start(next, span)? {
                Ok(made) => made,
                Err(copying) => match copying.from.part(0) {
                    Some(part) => {
                        making.push(copying);
                        next = part;
                        continue;
                    }
                    None => copying.finish(),
                },
            };
            // A copy made is given to the value it is part of, whose next part is copied next;
            // when it has no more, it is made and given to its own.
            loop {
                let Some(top) = making.last_mut() else { return Ok(made) };
                top.made.push(cell(made));
                if let Some(part) = top.from.part(top.made.len()) {
                    next = part;
                    break;
                }
                made = making.pop().expect("the top").finish();
            }
        }
    }

    /// Where `cloned` starts on a value: the copy, when it is made at once, or the value to be
    /// made of copies of its parts.
    fn copy_start(&mut self, value: Value, span: Span) -> Res<Result<Value, Copying>> {
        let value = strip(value);
        if let Value::Struct(name, _) | Value::Enum(name, ..) = &value {
            if let Some(func) = self.methods.get(&**name).and_then(|methods| methods.get("clone")).copied() {
                return Ok(Ok(self.call(func, Some(Value::Borrow(cell(value.clone()))), Vec::new(), span)?));
            }
        }
        // A value whose parts own nothing is copied here at once: most are, and the walk
        // below would take each part through it.
        if let Some(copy) = flat_copy(&value) {
            return Ok(Ok(copy));
        }
        let (kind, from) = match value {
            Value::Struct(name, fields) => (CopyOf::Struct(name), CopyFrom::Fields(fields)),
            Value::Enum(name, index, fields) => (CopyOf::Enum(name, index), CopyFrom::Cells(fields)),
            Value::Array(items) => (CopyOf::Array, CopyFrom::Items(items)),
            Value::List(items) => (CopyOf::List, CopyFrom::Cells(Rc::new(items.cells().clone()))),
            Value::Map(entries) => {
                let held: Vec<(Value, Cell)> = entries.borrow().values().cloned().collect();
                (CopyOf::Map(entries), CopyFrom::Entries(held))
            }
            Value::Set(items) => {
                let held: Vec<Value> = items.borrow().values().cloned().collect();
                (CopyOf::Set(items), CopyFrom::Values(held))
            }
            Value::Ptr(inner) => (CopyOf::Ptr, CopyFrom::Cells(Rc::new(vec![inner]))),
            other => return Ok(Ok(other.clone())),
        };
        Ok(Err(Copying { kind, from, made: Vec::new() }))
    }

    /// `a.equals(b)`: the struct's own `equals`, or field by field. The pairs of parts left to
    /// compare are on a list, not in a recursion, so that values however deep are compared
    /// (choice 1820); each pair is taken out of its places when its turn comes, and a type's
    /// own `equals` is called in the order the recursion called it.
    fn equal(&mut self, left: &Value, right: &Value, span: Span) -> Res<bool> {
        let mut left_over: Vec<(Cell, Cell)> = Vec::new();
        let mut next = Some((left.clone(), right.clone()));
        loop {
            let (left, right) = match next.take() {
                Some(pair) => pair,
                None => match left_over.pop() {
                    Some((a, b)) => (a.borrow().clone(), b.borrow().clone()),
                    None => return Ok(true),
                },
            };
            if !self.equal_here(left, right, &mut left_over, span)? {
                return Ok(false);
            }
        }
    }

    /// Whether two values may be equal: what decides it here, else their parts, put on the list
    /// in pairs, the first last.
    fn equal_here(&mut self, left: Value, right: Value, left_over: &mut Vec<(Cell, Cell)>, span: Span) -> Res<bool> {
        let (left, right) = (as_list(owned(left)), as_list(owned(right)));
        if let Some(result) = self.compared("equals", &left, &right, span)? {
            return Ok(matches!(result, Value::Bool(true)));
        }
        let mut pairs = |a: &[Cell], b: &[Cell]| left_over.extend(a.iter().cloned().zip(b.iter().cloned()).rev());
        // Collections: a list item by item in order; a set and a map by what they hold,
        // whatever the order.
        match (&left, &right) {
            // Integers, truths and characters of one kind are equal when their bytes are; any
            // other pair item by item, as their values.
            (Value::List(a), Value::List(b)) if a.is_bytes() || b.is_bytes() => {
                if a.len() != b.len() {
                    return Ok(false);
                }
                let same = a.bytes(|kind, left| b.bytes(|of, right| (kind == of && !matches!(kind, Kind::Float(_))).then(|| left == right))).flatten().flatten();
                if let Some(same) = same {
                    return Ok(same);
                }
                for at in 0..a.len() {
                    let (left, right) = (a.get(at).expect("an item in range"), b.get(at).expect("an item in range"));
                    if !self.equal(&left, &right, span)? {
                        return Ok(false);
                    }
                }
            }
            (Value::List(a), Value::List(b)) => {
                let (a, b) = (a.cells(), b.cells());
                if a.len() != b.len() {
                    return Ok(false);
                }
                pairs(&a, &b);
            }
            (Value::Set(a), Value::Set(b)) => {
                let (a, b) = (a.borrow(), b.borrow());
                return Ok(a.len() == b.len() && a.keys().all(|key| b.contains_key(key)));
            }
            (Value::Map(a), Value::Map(b)) => {
                let (a, b) = (a.borrow(), b.borrow());
                if a.len() != b.len() || !a.keys().all(|key| b.contains_key(key)) {
                    return Ok(false);
                }
                left_over.extend(a.keys().zip(a.values()).map(|(key, (_, value))| (value.clone(), b.get(key).expect("just tested").1.clone())).rev());
            }
            (Value::List(_) | Value::Map(_), _) => {}
            (Value::Struct(_, a), Value::Struct(_, b)) => pairs(&a.cells, &b.cells),
            // The paths an `IoError` names are not compared (choice 2444).
            (Value::Enum(name, a_index, a), Value::Enum(_, b_index, b)) if a_index == b_index && &**name == "std.IoError" => {
                let written = io_written(*a_index);
                pairs(&a[..written], &b[..written])
            }
            (Value::Enum(_, a_index, a), Value::Enum(_, b_index, b)) if a_index == b_index => pairs(a, b),
            (Value::Enum(..), Value::Enum(..)) => return Ok(false),
            // A `T?` that holds a value on one side only: the value may be one that is no key.
            (Value::Null, Value::Null) => {}
            (Value::Null, _) | (_, Value::Null) => return Ok(false),
            _ => return Ok(key_of(&left) == key_of(&right)),
        }
        Ok(true)
    }

    /// `a.compare(b)`: the struct's own `compare`; numbers and text have their order.
    fn compare(&mut self, left: &Value, right: &Value, span: Span) -> Res<std::cmp::Ordering> {
        let (left, right) = (owned(left.clone()), owned(right.clone()));
        match self.compared("compare", &left, &right, span)? {
            Some(Value::Int(_, result)) => Ok(result.cmp(&0)),
            _ => Ok(key_of(&left).cmp(&key_of(&right))),
        }
    }

    /// What the function of `sortBy` or of a search by a function (2438-2440) says of an item
    /// and a second item or the key: each is lent where the function takes it as `read`.
    fn by_order(&mut self, by: &By<'a>, item: &Value, other: &Value, span: Span) -> Res<std::cmp::Ordering> {
        let given = |value: &Value, lend: bool| if lend { Value::Borrow(cell(value.clone())) } else { value.clone() };
        let args = vec![given(item, by.lend[0]), given(other, by.lend[1])];
        match strip(self.call(by.func, None, args, span)?) {
            Value::Int(_, result) => Ok(result.cmp(&0)),
            _ => unreachable!("the checker has the function give an `int`"),
        }
    }

    /// `sortBy(f)` and `binarySearchBy`, `lowerBoundBy` and `upperBoundBy` of `(key, f)` on a
    /// list, an array or a slice: the same steps as `sort` and the searches, each comparison the
    /// function's.
    fn by_method(&mut self, recv: Value, name: &str, values: Vec<Value>, by: &By<'a>, span: Span) -> Res<Value> {
        if name == "sortBy" {
            match &recv {
                Value::List(items) => {
                    let sorted = self.sorted_by(items.cells().clone(), Some(by), span)?;
                    *items.cells_mut() = sorted;
                }
                // An array or a slice keeps its cells, which are those of its owner; the
                // values move between them.
                _ => {
                    let cells = cells_of(&recv);
                    let held = cells.cells().clone();
                    let order = self.sorted_by(held, Some(by), span)?;
                    let moved: Vec<Value> = order.iter().map(|item| item.borrow().clone()).collect();
                    for (item, value) in cells.cells().iter().zip(moved) {
                        *item.borrow_mut() = value;
                    }
                }
            }
            return Ok(Value::Void);
        }
        let key = &values[0];
        let items = cells_of(&recv);
        let (mut low, mut count) = (0, items.len());
        while count > 0 {
            let half = count / 2;
            let item = items.get(low + half).expect("an item in range");
            let ordering = self.by_order(by, &item, key, span)?;
            let before = match name {
                "upperBoundBy" => ordering.is_le(),
                _ => ordering.is_lt(),
            };
            if before {
                low += half + 1;
                count -= half + 1;
            } else {
                count = half;
            }
        }
        if name != "binarySearchBy" {
            return Ok(Value::Int(IntTy::Nint, low as i128));
        }
        if let Some(item) = items.get(low) {
            if self.by_order(by, &item, key, span)?.is_eq() {
                return Ok(Value::Int(IntTy::Nint, low as i128));
            }
        }
        Ok(Value::Null)
    }

    /// The cells of the items in order; equal items keep the order they had. The items are
    /// taken out while they are compared, so that a `compare` that fails leaves through here.
    ///
    /// The sort of compiled code (`sg_sort`), step for step, each `compare` in the same order
    /// (choice 1337): the runs the items already make, a run strictly in the reverse order turned
    /// round, a short one made 32 long by putting each next item in its place, then the runs
    /// merged two by two, two already in order only copied. A `compare` that does not put the
    /// items in one order gives the same items in the same places in both, and nothing panics.
    fn sorted(&mut self, cells: Vec<Cell>, span: Span) -> Res<Vec<Cell>> {
        self.sorted_by(cells, None, span)
    }

    /// The same, in the order of a named function (`sortBy`) where one is given.
    fn sorted_by(&mut self, cells: Vec<Cell>, by: Option<&By<'a>>, span: Span) -> Res<Vec<Cell>> {
        const RUN: usize = 32;
        let count = cells.len();
        let mut from = cells;
        if count < 2 {
            return Ok(from);
        }
        let less = |this: &mut Self, from: &[Cell], x: usize, y: usize| -> Res<bool> {
            let (a, b) = (from[x].borrow().clone(), from[y].borrow().clone());
            let order = match by {
                Some(by) => this.by_order(by, &a, &b, span)?,
                None => this.compare(&a, &b, span)?,
            };
            Ok(order == std::cmp::Ordering::Less)
        };
        let mut bounds = Vec::new();
        let mut start = 0;
        while start < count {
            let mut end = start + 1;
            if end < count && less(self, &from, end, start)? {
                while end < count && less(self, &from, end, end - 1)? {
                    end += 1;
                }
                from[start..end].reverse();
            } else {
                while end < count && !less(self, &from, end, end - 1)? {
                    end += 1;
                }
            }
            let want = (start + RUN).min(count);
            while end < want {
                let mut place = end;
                while place > start && less(self, &from, end, place - 1)? {
                    place -= 1;
                }
                // Only the run moves, as `memmove` in `sg_sort`: a `remove` and an `insert`
                // moved every item after it, which made sorting a long list quadratic.
                from[place..=end].rotate_right(1);
                end += 1;
            }
            bounds.push(start);
            start = end;
        }
        bounds.push(count);
        let mut runs = bounds.len() - 1;
        while runs > 1 {
            let mut to = Vec::with_capacity(count);
            let mut merged = 0;
            let mut r = 0;
            while r < runs {
                let (low, middle, high) = (bounds[r], bounds[(r + 1).min(runs)], bounds[(r + 2).min(runs)]);
                bounds[merged] = low;
                merged += 1;
                if middle == high || !less(self, &from, middle, middle - 1)? {
                    to.extend_from_slice(&from[low..high]);
                    r += 2;
                    continue;
                }
                let (mut i, mut j) = (low, middle);
                while i < middle && j < high {
                    if less(self, &from, j, i)? {
                        to.push(from[j].clone());
                        j += 1;
                    } else {
                        to.push(from[i].clone());
                        i += 1;
                    }
                }
                to.extend_from_slice(&from[i..middle]);
                to.extend_from_slice(&from[j..high]);
                r += 2;
            }
            bounds[merged] = count;
            runs = merged;
            from = to;
        }
        Ok(from)
    }

    /// The methods of `List<T>`, `HashMap<K, V>` and `HashSet<T>`.
    fn collection_method(&mut self, recv: Value, name: &str, mut args: Vec<Value>, span: Span) -> Res<Value> {
        match (&recv, name) {
            (Value::List(items), "indexOf" | "contains") => {
                let mut found = None;
                if items.is_bytes() {
                    for at in 0..items.len() {
                        let item = items.get(at).expect("an item in range");
                        if self.equal(&item, &args[0], span)? {
                            found = Some(at);
                            break;
                        }
                    }
                } else {
                    let items: Vec<Cell> = items.cells().clone();
                    for (at, item) in items.iter().enumerate() {
                        let item = item.borrow().clone();
                        if self.equal(&item, &args[0], span)? {
                            found = Some(at);
                            break;
                        }
                    }
                }
                Ok(match (name, found) {
                    ("contains", _) => Value::Bool(found.is_some()),
                    (_, Some(at)) => Value::Int(IntTy::Nint, at as i128),
                    (_, None) => Value::Null,
                })
            }
            // The first place whose item is not less than the value (`upperBound`: greater
            // than it), found by halving; `binarySearch` gives it if the item there is equal.
            (Value::List(items), "binarySearch" | "lowerBound" | "upperBound") => {
                let items = items.clone();
                let (mut low, mut count) = (0, items.len());
                while count > 0 {
                    let half = count / 2;
                    let item = items.get(low + half).expect("an item in range");
                    let ordering = self.compare(&item, &args[0], span)?;
                    let before = match name {
                        "upperBound" => ordering.is_le(),
                        _ => ordering.is_lt(),
                    };
                    if before {
                        low += half + 1;
                        count -= half + 1;
                    } else {
                        count = half;
                    }
                }
                if name != "binarySearch" {
                    return Ok(Value::Int(IntTy::Nint, low as i128));
                }
                if let Some(item) = items.get(low) {
                    if self.compare(&item, &args[0], span)?.is_eq() {
                        return Ok(Value::Int(IntTy::Nint, low as i128));
                    }
                }
                Ok(Value::Null)
            }
            (Value::List(items), "sort") if items.sort_bytes() => Ok(Value::Void),
            (Value::List(items), "sort") => {
                let sorted = self.sorted(items.cells().clone(), span)?;
                *items.cells_mut() = sorted;
                Ok(Value::Void)
            }
            // A key looked up by a slice is put in as a list of its own (choice 1853), not as
            // the cells of what the slice looks at.
            (Value::Map(_), "getOrAdd") if matches!(args[0], Value::List(_) | Value::Array(_) | Value::Slice(_) | Value::Bytes(..)) => {
                let given = cells_of(&args[0]);
                let items = match given.is_bytes() {
                    true => Value::List(given),
                    false => Value::List(Items::of(given.cells().to_vec())),
                };
                args[0] = self.cloned(&items, span)?;
                Ok(collection_method(recv, name, args))
            }
            (Value::Map(entries), "add") => {
                let value = args.remove(1);
                let key = args.remove(0);
                let added = map_add(&mut entries.borrow_mut(), key, value);
                if let Err(key) = added {
                    let shown = self.show(&key, true, span)?;
                    return Err(already_in_map(&shown, span).into());
                }
                Ok(Value::Void)
            }
            _ => Ok(collection_method(recv, name, args)),
        }
    }

    fn flush_out(&mut self) -> Res<()> {
        self.io.out.borrow_mut().flush().map_err(output_failed)
    }

    /// `File.readText(path)` and the others: each gives `Ok` with what it read, or `Error`
    /// with an `IoError`.
    fn io(&mut self, call: IoCall, args: &'a [Expr], frame: &mut Frame) -> Res<Value> {
        let values = self.values(args, frame)?;
        self.io_values(call, values)
    }

    /// A task that has ended with `value`, to be awaited.
    fn ended_task(&mut self, value: Value, at: Span) -> Value {
        let task = Rc::new(RefCell::new(Task { state: TaskState::Done(Some(value)), started: at, waiters: Vec::new(), fiber: None, bounded: false }));
        self.started.push(task.clone());
        Value::Task(task)
    }

    fn io_values(&mut self, call: IoCall, values: Vec<Value>) -> Res<Value> {
        let path = match values.first().map(|value| strip(value.clone())) {
            Some(Value::Str(path)) => path,
            _ => unreachable!("the checker makes a path text"),
        };
        Ok(failed_at(self.io_values_bare(call, values)?, &[path]))
    }

    /// `io_values` before the path is named in its error.
    fn io_values_bare(&mut self, call: IoCall, values: Vec<Value>) -> Res<Value> {
        let mut values = values.into_iter().map(strip);
        let Some(Value::Str(path)) = values.next() else { unreachable!("the checker makes a path text") };
        let path = path.to_string();
        // No file has a name with a zero byte in it; the system would see the name end there.
        if path.contains('\0') {
            return Ok(failed(io_cause(None, Some(crate::sys::NOT_FOUND))));
        }
        // The name as the system writes it (choice 1950).
        let name = crate::names::os_of(&path);
        // What Windows says differently is said as Linux and macOS say it (`refine`).
        let done = |result: std::io::Result<Value>| match result {
            Ok(value) => ok(value),
            Err(error) => {
                let error = crate::sys::refine(&path, error);
                failed(io_cause(Some(&error), error.raw_os_error()))
            }
        };
        Ok(match call {
            IoCall::ReadText => match std::fs::read(&name) {
                Ok(bytes) => text_read(bytes, 0),
                Err(error) => done(Err(error)),
            },
            IoCall::ReadBytes => done(std::fs::read(&name).map(|bytes| Value::List(Items::of_bytes(Kind::Int(IntTy::Byte), bytes)))),
            IoCall::WriteText | IoCall::AppendText => {
                let Some(Value::Str(text)) = values.next() else { unreachable!("the checker makes the second argument text") };
                done(write_file(&name, text.as_bytes(), call == IoCall::AppendText).map(|()| Value::Void))
            }
            IoCall::WriteBytes => {
                let bytes = byte_values(&values.next().expect("bytes"));
                done(write_file(&name, &bytes, false).map(|()| Value::Void))
            }
            // A folder opens, but cannot be read: it is told at once, as compiled code does.
            IoCall::Open => done(std::fs::File::open(&name).and_then(|file| match file.metadata()?.is_dir() {
                true => Err(std::io::Error::from_raw_os_error(crate::sys::IS_DIR)),
                false => Ok(Value::Reader(Rc::new(RefCell::new(Reader { file: Some(FileBlock::new(file)), net: None, pipe: None, done: 0, seekable: true })))),
            })),
            // Only a regular file is opened: anything else is refused before it is (1873).
            IoCall::OpenRegular => match crate::sys::open_regular(&path) {
                Ok(Some(file)) => ok(Value::Reader(Rc::new(RefCell::new(Reader { file: Some(FileBlock::new(file)), net: None, pipe: None, done: 0, seekable: true })))),
                Ok(None) => failed(io_not_a_file()),
                Err(error) => done(Err(error)),
            },
            IoCall::Create | IoCall::OpenAppend | IoCall::OpenWrite | IoCall::OpenUpdate => {
                let opened = match call {
                    IoCall::Create => std::fs::File::create(&name),
                    // The file must be there, and is read as well as written (2073).
                    IoCall::OpenUpdate => std::fs::OpenOptions::new().read(true).write(true).open(&name),
                    IoCall::OpenWrite => std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(&name),
                    _ => std::fs::OpenOptions::new().append(true).create(true).open(&name),
                };
                let seekable = call != IoCall::OpenAppend;
                done(opened.map(|file| Value::Writer(Rc::new(RefCell::new(Writer { sink: Sink::File(Some(file)), buffer: Vec::new(), failed: None, seekable, pipe: false, both: call == IoCall::OpenUpdate })))))
            }
        })
    }

    /// `File.delete(path)`, `File.move(from, to)` and the other calls of the file system and of
    /// the environment beyond reading and writing a file. Each asks the system what compiled code
    /// asks it, so the two give the same answers.
    fn system(&mut self, call: SystemCall, args: &'a [Expr], frame: &mut Frame) -> Res<Value> {
        if call == SystemCall::WaitAsync {
            return self.wait_async(args, frame);
        }
        if matches!(
            call,
            SystemCall::SignalListen | SystemCall::SignalNext | SystemCall::SignalNextAsync | SystemCall::SignalStop | SystemCall::SignalRaise | SystemCall::SignalNumber
        ) {
            return self.signals(call, args, frame);
        }
        if matches!(call, SystemCall::WatchNext | SystemCall::WatchWaitAsync | SystemCall::WatchStop) {
            return self.watching(call, args, frame);
        }
        if call.rooted() || call == SystemCall::OpenTemp {
            return self.rooted(call, args, frame);
        }
        if matches!(
            call,
            SystemCall::UdpBind
                | SystemCall::UdpConnect
                | SystemCall::UdpSend
                | SystemCall::UdpSendAsync
                | SystemCall::UdpReceive
                | SystemCall::UdpReceiveAsync
                | SystemCall::SocketName
                | SystemCall::StreamName
                | SystemCall::StreamOption
                | SystemCall::CloseSocket
                | SystemCall::UdpAdopt
                | SystemCall::InterfaceIndex
                | SystemCall::Lookup
                | SystemCall::LookupAsync
        ) {
            return self.datagrams(call, args, frame);
        }
        let mut values = Vec::new();
        for (at, arg) in args.iter().enumerate() {
            let value = self.expr(arg, frame)?;
            // The text `System.run` keeps the output in is written where it is.
            values.push(if call == SystemCall::Run && at == 11 { value } else { owned(value) });
        }
        let named = |at: usize| match &values[at] {
            Value::Str(text) => text.clone(),
            _ => unreachable!("the checker makes a path text"),
        };
        if call == SystemCall::ErrorAt {
            return Ok(io_named(values[0].clone(), &[named(1)]));
        }
        let paths: Vec<Rc<String>> = call.error_paths().iter().map(|&at| named(at)).collect();
        let result = self.system_values(call, values, args)?;
        Ok(failed_at(result, &paths))
    }

    /// `system` with the arguments worked out, before the paths are named in its error.
    fn system_values(&mut self, call: SystemCall, values: Vec<Value>, args: &'a [Expr]) -> Res<Value> {
        let text = |at: usize| match &values[at] {
            Value::Str(text) => text.to_string(),
            _ => unreachable!("the checker makes it text"),
        };
        let first = match values.first() {
            Some(Value::Str(text)) => text.to_string(),
            _ => String::new(),
        };
        let done = |result: std::io::Result<Value>| match result {
            Ok(value) => ok(value),
            Err(error) => {
                let error = crate::sys::refine(&first, error);
                failed(io_cause(Some(&error), error.raw_os_error()))
            }
        };
        let not_found = || failed(io_cause(None, Some(crate::sys::NOT_FOUND)));
        // No file has a zero byte in its name: such a path is not found.
        let paths = call.paths();
        if call == SystemCall::ColourTerminal {
            return Ok(Value::Bool(self.io.world.borrow().err_colour));
        }
        if call == SystemCall::CharCategory {
            let Value::Char(c) = values[0] else { unreachable!("the checker makes it a `char`") };
            return Ok(Value::Int(IntTy::Int, i128::from(crate::unicode::category(c))));
        }
        // The processor's instructions are the compiled program's: interpreted, `std` works the
        // checksums out itself.
        if call == SystemCall::Crc32Hardware {
            return Ok(Value::Int(IntTy::Long, -1));
        }
        if call == SystemCall::Sha256Hardware {
            return Ok(Value::Bool(false));
        }
        // Names of the system as text and back (choices 1950 and 1952).
        if call == SystemCall::NameBytes {
            let Value::List(into) = &values[1] else { unreachable!("the checker makes it a list") };
            let name = text(0);
            let bytes = crate::names::bytes_of(&name);
            into.add_bytes(&bytes);
            return Ok(Value::Void);
        }
        if call == SystemCall::NameText {
            return Ok(Value::Str(Rc::new(crate::names::text_of(&byte_values(&values[0])))));
        }
        if call == SystemCall::Executable {
            return Ok(Value::Int(IntTy::Long, executable(&text(0))));
        }
        // `reader.info()`: what the system knows of the open file (1873).
        if call == SystemCall::ReaderStatus {
            let Value::Reader(reader) = &values[0] else { unreachable!("the checker makes it a reader") };
            let info = match &reader.borrow().file {
                Some(block) => block.get_ref().metadata(),
                None => return Ok(failed(Value::Enum("std.IoError".into(), 15, Rc::new(Vec::new())))),
            };
            return Ok(match info {
                Ok(info) => status_fields(&info, &values[1]),
                Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
            });
        }
        if call == SystemCall::Run {
            return self.run_child(values);
        }
        let number = |at: usize| match &values[at] {
            Value::Int(_, number) => *number,
            _ => unreachable!("the checker makes it a number"),
        };
        match call {
            SystemCall::Start => return self.start_child(values, args[0].span),
            SystemCall::Wait => {
                let ended = self.reap(number(0) as i64);
                for (slot, value) in cells_of(&values[1]).cells().iter().zip([ended.0, ended.1]) {
                    *slot.borrow_mut() = Value::Int(IntTy::Long, i128::from(value));
                }
                return Ok(Value::Void);
            }
            SystemCall::Signal => {
                // The program is not taken away before it is waited for, so the number is still
                // its own.
                crate::sys::signal(number(0) as i64, number(1) as i64);
                return Ok(Value::Void);
            }
            SystemCall::TryWait => return Ok(self.try_reap(number(0) as i64, &values[1])),
            SystemCall::Detach => {
                self.detach_child(number(0) as i64, args[0].span)?;
                return Ok(Value::Void);
            }
            SystemCall::PipeEnds => {
                return Ok(match std::io::pipe() {
                    Ok((reader, writer)) => {
                        let ends = [i128::from(crate::sys::fd_of(reader)), i128::from(crate::sys::fd_of(writer))];
                        for (slot, value) in cells_of(&values[0]).cells().iter().zip(ends) {
                            *slot.borrow_mut() = Value::Int(IntTy::Long, value);
                        }
                        ok(Value::Void)
                    }
                    Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
                });
            }
            SystemCall::CloseEnd => {
                if number(0) >= 0 {
                    // SAFETY: the end was made by `System.pipeEnds`, and this closes it once.
                    drop(unsafe { crate::sys::file_of_fd(number(0) as crate::sys::RawFd) });
                }
                return Ok(Value::Void);
            }
            SystemCall::ProcessId => {
                let id = match number(0) {
                    0 => i64::from(std::process::id()),
                    _ => crate::sys::parent_id(),
                };
                return Ok(Value::Int(IntTy::Long, i128::from(id)));
            }
            SystemCall::SignalGroup => {
                crate::sys::signal_group(number(0) as i64, number(1) as i64, number(2) as i64);
                return Ok(Value::Void);
            }
            SystemCall::WaitChange => return Ok(self.wait_change(number(0) as i64, matches!(values[1], Value::Bool(true)), &values[2])),
            SystemCall::TerminalFront => {
                return Ok(match crate::sys::terminal_front(number(0) as i64) {
                    Ok(()) => ok(Value::Void),
                    Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
                });
            }
            SystemCall::ResizeTerminal => {
                return Ok(match crate::sys::resize_terminal(number(0) as i64, number(1) as i64, number(2) as i64) {
                    Ok(()) => ok(Value::Void),
                    Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
                });
            }
            SystemCall::CloseTerminal => {
                crate::sys::close_terminal(number(0) as i64);
                return Ok(Value::Void);
            }
            SystemCall::TerminalSize => {
                return Ok(match crate::sys::terminal_size() {
                    Ok((rows, columns)) => {
                        for (slot, value) in cells_of(&values[0]).cells().iter().zip([rows, columns]) {
                            *slot.borrow_mut() = Value::Int(IntTy::Long, i128::from(value));
                        }
                        ok(Value::Void)
                    }
                    Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
                });
            }
            // The settings of the terminal travel as 16 numbers of 8 bytes each.
            SystemCall::TerminalRaw => {
                let mut saved = [0u8; 128];
                return Ok(match crate::sys::terminal_raw(&mut saved) {
                    Ok(()) => {
                        for (slot, word) in cells_of(&values[0]).cells().iter().zip(saved.chunks(8)) {
                            let word = i64::from_le_bytes(word.try_into().unwrap_or([0; 8]));
                            *slot.borrow_mut() = Value::Int(IntTy::Long, i128::from(word));
                        }
                        ok(Value::Void)
                    }
                    Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
                });
            }
            SystemCall::TerminalRestore => {
                let mut saved = [0u8; 128];
                for (word, slot) in saved.chunks_mut(8).zip(cells_of(&values[0]).cells().iter()) {
                    if let Value::Int(_, number) = &*slot.borrow() {
                        word.copy_from_slice(&(*number as i64).to_le_bytes());
                    }
                }
                return Ok(match crate::sys::terminal_restore(&saved) {
                    Ok(()) => ok(Value::Void),
                    Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
                });
            }
            SystemCall::SignalId => {
                return Ok(match crate::sys::signal_id(number(0) as i64, number(1) as i64) {
                    Ok(()) => ok(Value::Void),
                    Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
                });
            }
            SystemCall::PipeReader => {
                // SAFETY: the end of the pipe was made by `System.start` and is owned by nothing else.
                let file = unsafe { crate::sys::file_of_fd(number(0) as crate::sys::RawFd) };
                let terminal = std::io::IsTerminal::is_terminal(&file);
                let pipe = PipeIn { input: crate::input::Input::new(Box::new(PipeSource(file)), true), terminal };
                return Ok(Value::Reader(Rc::new(RefCell::new(Reader { file: None, net: None, pipe: Some(pipe), done: 0, seekable: false }))));
            }
            SystemCall::PipeWriter => {
                // SAFETY: as above.
                let file = unsafe { crate::sys::file_of_fd(number(0) as crate::sys::RawFd) };
                return Ok(Value::Writer(Rc::new(RefCell::new(Writer { sink: Sink::File(Some(file)), buffer: Vec::new(), failed: None, seekable: false, pipe: true, both: false }))));
            }
            _ => {}
        }
        // What `File.mapRead` gave is taken away (1980).
        if call == SystemCall::Unmap {
            let pointer = raw_of(&values[0]);
            if pointer.addr != 0 {
                let _ = crate::raw::free(pointer, 1);
            }
            return Ok(Value::Void);
        }
        // A mode of Unix is from 0 to 0o7777 (1978).
        if call == SystemCall::SetPermissions && !(0..=0o7777).contains(&number(1)) {
            return Ok(failed(io_cause(Some(&std::io::ErrorKind::InvalidInput.into()), None)));
        }
        if call != SystemCall::Variable && (0..paths).any(|at| text(at).contains('\0')) {
            return Ok(not_found());
        }
        // A path as the system writes it (choice 1950).
        let os = |at: usize| crate::names::os_of(&text(at));
        Ok(match call {
            SystemCall::Delete => done(remove_file(&text(0)).map(|()| Value::Void)),
            SystemCall::Move => done(rename_new(&text(0), &text(1)).map(|()| Value::Void)),
            SystemCall::Replace => done(std::fs::rename(os(0), os(1)).map(|()| Value::Void)),
            SystemCall::Copy => done(copy_new(&text(0), &text(1)).map(|()| Value::Void)),
            SystemCall::CreateLink => done(crate::sys::create_link(&text(0), &text(1)).map(|()| Value::Void)),
            // A folder has no second name: `IsDirectory` on every system, where Linux and macOS say EPERM.
            SystemCall::CreateHardLink => done(std::fs::hard_link(os(0), os(1)).map(|()| Value::Void).map_err(|error| match std::fs::metadata(os(0)) {
                Ok(info) if info.is_dir() && error.kind() == std::io::ErrorKind::PermissionDenied => std::io::Error::from_raw_os_error(crate::sys::IS_DIR),
                _ => error,
            })),
            SystemCall::ReadLink => done(crate::sys::read_link(&text(0)).map(|bytes| Value::Str(Rc::new(crate::names::text_of(&bytes))))),
            SystemCall::SetPermissions => done(crate::sys::set_permissions(&text(0), number(1) as u32).map(|()| Value::Void)),
            SystemCall::LinkStatus => match std::fs::symlink_metadata(os(0)) {
                Ok(info) => {
                    status_fields(&info, &values[1]);
                    if let Some(slot) = cells_of(&values[1]).cells().first() {
                        *slot.borrow_mut() = Value::Int(IntTy::Long, i128::from(crate::sys::link_kind(&os(0), &info)));
                    }
                    ok(Value::Void)
                }
                Err(error) => done(Err(error)),
            },
            // Read into a block of raw memory, whose items the interpreter checks; compiled code
            // maps the file (1980).
            SystemCall::MapRead => {
                let file = match crate::sys::open_regular(&text(0)) {
                    Ok(Some(file)) => file,
                    Ok(None) => return Ok(failed(io_not_a_file())),
                    Err(error) => return Ok(done(Err(error))),
                };
                let mut bytes = Vec::new();
                if let Err(error) = (&file).read_to_end(&mut bytes) {
                    return Ok(done(Err(error)));
                }
                if let Some(slot) = cells_of(&values[1]).cells().first() {
                    *slot.borrow_mut() = Value::Int(IntTy::Long, bytes.len() as i128);
                }
                if bytes.is_empty() {
                    return Ok(ok(Value::Raw(crate::raw::RawPtr::NULL)));
                }
                match crate::raw::allocate(bytes.len(), 1, 1) {
                    Ok(block) => {
                        // SAFETY: the block was just made with room for the bytes.
                        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), block.addr as *mut u8, bytes.len()) };
                        ok(Value::Raw(block))
                    }
                    Err(_) => failed(io_cause(Some(&std::io::ErrorKind::OutOfMemory.into()), None)),
                }
            }
            SystemCall::CreateDirectory => done(std::fs::create_dir(os(0)).map(|()| Value::Void)),
            SystemCall::RemoveDirectory => done(std::fs::remove_dir(os(0)).map(|()| Value::Void)),
            SystemCall::RemoveAll => done(remove_all(&text(0)).map(|()| Value::Void)),
            SystemCall::SyncDirectory => done(crate::sys::sync_folder(&text(0)).map(|()| Value::Void)),
            SystemCall::List => {
                let mut found = Vec::new();
                let listed = std::fs::read_dir(os(0)).and_then(|entries| {
                    for entry in entries {
                        let entry = entry?;
                        let kind = entry.file_type().map(|kind| kind_code(&kind)).unwrap_or(3);
                        found.push((entry.file_name().as_encoded_bytes().to_vec(), kind));
                    }
                    Ok(())
                });
                if let Err(error) = listed {
                    return Ok(done(Err(error)));
                }
                found.sort();
                // Each name made text (choice 1950), after the sort by its bytes.
                let names: Vec<_> = found.iter().map(|(name, _)| cell(Value::Str(Rc::new(crate::names::text_of(name))))).collect();
                let (Value::List(into), Value::List(kinds)) = (&values[1], &values[2]) else { unreachable!("the checker makes them lists") };
                into.cells_mut().extend(names);
                kinds.cells_mut().extend(found.iter().map(|(_, kind)| cell(Value::Int(IntTy::Byte, i128::from(*kind)))));
                ok(Value::Void)
            }
            SystemCall::Status => match std::fs::metadata(os(0)) {
                // A point of Windows that is not followed (a socket of the machine) is `Other`, as
                // compiled code says it and as a socket is on Linux and macOS.
                #[cfg(windows)]
                Ok(info) if crate::sys::unfollowed(&os(0), &info) => {
                    status_fields(&info, &values[1]);
                    if let Some(slot) = cells_of(&values[1]).cells().first() {
                        *slot.borrow_mut() = Value::Int(IntTy::Long, 3);
                    }
                    ok(Value::Void)
                }
                Ok(info) => status_fields(&info, &values[1]),
                Err(error) => done(Err(error)),
            },
            SystemCall::Current => match std::env::current_dir() {
                Ok(folder) => ok(Value::Str(Rc::new(crate::names::text_of_os(folder.as_os_str())))),
                Err(error) => done(Err(error)),
            },
            SystemCall::MakeTemp => done(make_temp(&text(0), false).map(|folder| Value::Str(Rc::new(folder)))),
            SystemCall::MakeTempFile => done(make_temp(&text(0), true).map(|file| Value::Str(Rc::new(file)))),
            SystemCall::TempFolder => ok(Value::Str(Rc::new(crate::sys::temp_folder()))),
            SystemCall::WatchStart => {
                let all = matches!(values[1], Value::Bool(true));
                done(crate::watch::start(std::path::Path::new(&os(0)), all).map(|id| Value::Int(IntTy::Long, i128::from(id))))
            }
            SystemCall::Executable
            | SystemCall::Unmap
            | SystemCall::ReaderStatus
            | SystemCall::Run
            | SystemCall::Start
            | SystemCall::Wait
            | SystemCall::WaitAsync
            | SystemCall::TryWait
            | SystemCall::Detach
            | SystemCall::PipeEnds
            | SystemCall::CloseEnd
            | SystemCall::ProcessId
            | SystemCall::SignalId
            | SystemCall::SignalGroup
            | SystemCall::WaitChange
            | SystemCall::TerminalFront
            | SystemCall::ResizeTerminal
            | SystemCall::CloseTerminal
            | SystemCall::TerminalRaw
            | SystemCall::TerminalRestore
            | SystemCall::TerminalSize
            | SystemCall::Signal
            | SystemCall::PipeReader
            | SystemCall::PipeWriter
            | SystemCall::UdpBind
            | SystemCall::UdpConnect
            | SystemCall::UdpSend
            | SystemCall::UdpSendAsync
            | SystemCall::UdpReceive
            | SystemCall::UdpReceiveAsync
            | SystemCall::SocketName
            | SystemCall::StreamName
            | SystemCall::StreamOption
            | SystemCall::CloseSocket
            | SystemCall::UdpAdopt
            | SystemCall::InterfaceIndex
            | SystemCall::Lookup
            | SystemCall::LookupAsync
            | SystemCall::SignalListen
            | SystemCall::SignalNext
            | SystemCall::SignalNextAsync
            | SystemCall::SignalStop
            | SystemCall::SignalRaise
            | SystemCall::SignalNumber
            | SystemCall::WatchNext
            | SystemCall::WatchWaitAsync
            | SystemCall::WatchStop
            | SystemCall::RootOpen
            | SystemCall::RootReader
            | SystemCall::RootWriter
            | SystemCall::RootStatus
            | SystemCall::RootList
            | SystemCall::RootMake
            | SystemCall::RootRemove
            | SystemCall::RootClose
            | SystemCall::OpenTemp
            | SystemCall::ColourTerminal
            | SystemCall::CharCategory
            | SystemCall::NameBytes
            | SystemCall::NameText
            | SystemCall::Crc32Hardware
            | SystemCall::Sha256Hardware
            | SystemCall::ErrorAt => unreachable!("done above"),
            SystemCall::Variable => {
                let name = text(0);
                // A name with `=` or a zero byte in it is no variable's name.
                let found = match name.is_empty() || name.contains(['=', '\0']) {
                    true => None,
                    false => std::env::var_os(crate::names::os_of(&name)),
                };
                match found {
                    Some(value) => {
                        let Value::List(into) = &values[1] else { unreachable!("the checker makes it a list") };
                        let bytes = value.as_encoded_bytes();
                        into.add_bytes(bytes);
                        Value::Bool(true)
                    }
                    None => Value::Bool(false),
                }
            }
        })
    }

    /// `System.start`: starts the program and goes on. Its streams go where `ways` says (see
    /// `SystemCall::Start`): its input is the run's, nothing, the text (written by a thread of its
    /// own), a pipe whose end the program keeps, a file or the end of a pipe of a `Pipeline`; its
    /// output and its standard error are pipes it keeps when asked for, files, nothing or the end
    /// of a pipe, and otherwise pipes read by threads and written out to the run's when it is
    /// waited for (see `Kid`).
    fn start_child(&mut self, values: Vec<Value>, at: Span) -> Res<Value> {
        use std::io::Read;
        let ways = ways_of(&values[7]);
        #[cfg(windows)]
        if ways.get(8).copied().unwrap_or(0) != 0 {
            return self.start_at_console(&values, &ways);
        }
        let mut command = command_of(&values);
        // A pseudo terminal made for it (2043): the end kept here, and the end it gets.
        let terminal = match ways.get(8).copied().unwrap_or(0) {
            0 => None,
            rows => match crate::sys::open_terminal(rows, ways[9]) {
                Ok(ends) => Some(ends),
                Err(error) => return Ok(failed(io_cause(Some(&error), error.raw_os_error()))),
            },
        };
        let streams = match Streams::of(&ways, &texts_of(&values[9]), terminal.as_ref().map(|(_, theirs)| theirs)) {
            Ok(streams) => streams,
            Err(error) => return Ok(failed(io_cause(Some(&error), error.raw_os_error()))),
        };
        let Streams { input, output, error, out_pipe, err_pipe } = streams;
        command.stdin(input).stdout(output).stderr(error);
        // Its group, its session and the terminal it is put in front at (2023, 2024, 2034).
        let tty = match crate::sys::grouped(&mut command, &ways) {
            Ok(tty) => tty,
            Err(error) => return Ok(failed(io_cause(Some(&error), error.raw_os_error()))),
        };
        // The terminal made for it is the controlling one of the session it makes, from the first
        // stream that goes there.
        if terminal.is_some() {
            if let Some(at) = ways[..3].iter().position(|way| *way == 7) {
                crate::sys::controlled(&mut command, at as std::ffi::c_int);
            }
        }
        self.flush_out()?;
        let _ = self.io.world.borrow_mut().err.flush();
        let spawned = command.spawn();
        // The ends the program writes into are let go of here, so that a reader of them sees the
        // end once the program has ended; on macOS a copy of the end of its terminal is kept while
        // it runs (2675, `sys::terminal_reader`).
        drop(command);
        drop(tty);
        #[cfg(target_os = "macos")]
        let held = terminal.as_ref().and_then(|(_, theirs)| theirs.try_clone().ok());
        let ours = terminal.map(|(ours, _)| ours);
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                let error = crate::sys::not_started(error, &values[2]);
                return Ok(failed(io_cause(Some(&error), error.raw_os_error())));
            }
        };
        // The number, the three ends kept here, and what names the program to the calls of the
        // system: the number again, which the interpreter keeps its children by on every system.
        let mut made = [i128::from(child.id()), -1, -1, -1, i128::from(child.id()), -1, -1, -1];
        // The end of the terminal kept here: read, written, and kept to resize it, each a
        // descriptor of its own.
        if let Some(ours) = ours {
            let copies = ours.try_clone().and_then(|reader| Ok((reader, ours.try_clone()?)));
            match copies {
                Ok((reader, writer)) => {
                    #[cfg(target_os = "macos")]
                    let reader = match held {
                        Some(held) => crate::sys::terminal_reader(reader, held, child.id()),
                        None => reader,
                    };
                    made[5] = i128::from(crate::sys::fd_of(reader));
                    made[6] = i128::from(crate::sys::fd_of(writer));
                    made[7] = i128::from(crate::sys::fd_of(ours));
                }
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Ok(failed(io_cause(Some(&error), error.raw_os_error())));
                }
            }
        }
        // A thread the system refuses ends the run with a panic, and the program started is
        // stopped first.
        let copy = |child: &mut std::process::Child, what: &str, work: Box<dyn FnOnce() -> Vec<u8> + Send>| match beside(at, what, work) {
            Ok(thread) => Ok(thread),
            Err(stop) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(stop)
            }
        };
        if let Some(feed) = child.stdin.take() {
            match ways[0] {
                2 => {
                    let Value::Str(text) = &values[8] else { unreachable!("the checker makes it text") };
                    let text = text.to_string();
                    let mut feed = feed;
                    // A program that ends before it reads all of it is no error.
                    copy(&mut child, "the input of a program", Box::new(move || {
                        let _ = feed.write_all(text.as_bytes());
                        Vec::new()
                    }))?;
                }
                _ => made[1] = i128::from(crate::sys::fd_of(feed)),
            }
        }
        let mut copies = Vec::new();
        if let Some(output) = out_pipe {
            match ways[1] {
                1 => made[2] = i128::from(crate::sys::fd_of(output)),
                _ => {
                    let mut output = output;
                    copies.push((copy(&mut child, "the output of a program", Box::new(move || {
                        let mut kept = Vec::new();
                        let _ = output.read_to_end(&mut kept);
                        kept
                    }))?, false));
                }
            }
        }
        if let Some(error) = err_pipe {
            match ways[2] {
                1 => made[3] = i128::from(crate::sys::fd_of(error)),
                _ => {
                    let mut error = error;
                    copies.push((copy(&mut child, "the output of a program", Box::new(move || {
                        let mut kept = Vec::new();
                        let _ = error.read_to_end(&mut kept);
                        kept
                    }))?, true));
                }
            }
        }
        self.io.children.borrow_mut().insert(made[0] as i64, Kid { child: Child::Plain(child), copies });
        for (slot, value) in cells_of(&values[10]).cells().iter().zip(made) {
            *slot.borrow_mut() = Value::Int(IntTy::Long, value);
        }
        Ok(ok(Value::Void))
    }

    /// `System.start` of a program at a pseudo console of Windows (2043): all three of its streams
    /// are the console's, whose screen is read and keys written through the ends `made` gets.
    #[cfg(windows)]
    fn start_at_console(&mut self, values: &[Value], ways: &[i128]) -> Res<Value> {
        self.flush_out()?;
        let _ = self.io.world.borrow_mut().err.flush();
        let (child, screen, keys, console) = match crate::sys::start_at_console(values, ways[8], ways[9]) {
            Ok(started) => started,
            Err(error) => {
                let error = crate::sys::not_started(error, &values[2]);
                return Ok(failed(io_cause(Some(&error), error.raw_os_error())));
            }
        };
        let pid = i128::from(child.id());
        let made = [pid, -1, -1, -1, pid, i128::from(crate::sys::fd_of(screen)), i128::from(crate::sys::fd_of(keys)), i128::from(console)];
        self.io.children.borrow_mut().insert(pid as i64, Kid { child: Child::Console(child), copies: Vec::new() });
        for (slot, value) in cells_of(&values[10]).cells().iter().zip(made) {
            *slot.borrow_mut() = Value::Int(IntTy::Long, value);
        }
        Ok(ok(Value::Void))
    }

    /// `System.wait`: waits for the program and takes it away; what it wrote to an output it
    /// shares with the run goes out there now. 0 and the code, or 1 and the signal.
    fn reap(&mut self, pid: i64) -> (i64, i64) {
        let Some(mut kid) = self.io.children.borrow_mut().remove(&pid) else { return (0, 0) };
        let ended = kid.child.wait().map_or((0, 0), ended_as);
        self.copied(kid.copies);
        ended
    }

    /// What a program waited for wrote to an output it shares with the run, written out there.
    fn copied(&mut self, copies: Vec<(std::thread::JoinHandle<Vec<u8>>, bool)>) {
        for (copy, err) in copies {
            let bytes = copy.join().unwrap_or_default();
            if bytes.is_empty() {
                continue;
            }
            match err {
                true => {
                    let mut world = self.io.world.borrow_mut();
                    let _ = world.err.write_all(&bytes).and_then(|()| world.err.flush());
                }
                false => {
                    let mut out = self.io.out.borrow_mut();
                    let _ = out.write_all(&bytes).and_then(|()| out.flush());
                }
            }
        }
    }

    /// `System.tryWait`: takes the program away when it has ended, as `reap` does, and `true`;
    /// `false` while it runs.
    fn try_reap(&mut self, pid: i64, ended: &Value) -> Value {
        let status = match self.io.children.borrow_mut().get_mut(&pid) {
            Some(kid) => kid.child.try_wait(),
            None => return ok(Value::Bool(false)),
        };
        match status {
            Ok(None) => ok(Value::Bool(false)),
            Ok(Some(status)) => {
                let kid = self.io.children.borrow_mut().remove(&pid).expect("looked at above");
                self.copied(kid.copies);
                let (kind, number) = ended_as(status);
                for (slot, value) in cells_of(ended).cells().iter().zip([kind, number]) {
                    *slot.borrow_mut() = Value::Int(IntTy::Long, i128::from(value));
                }
                ok(Value::Bool(true))
            }
            Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
        }
    }

    /// `System.waitChange` (2036): the next change of the program, waited for when `block`. One
    /// that ended has been taken away, as by `try_reap`; a pause or a going on leaves it as it is.
    /// Windows pauses no program, so there its end is the only change.
    #[cfg(unix)]
    fn wait_change(&mut self, pid: i64, block: bool, ended: &Value) -> Value {
        if !self.io.children.borrow().contains_key(&pid) {
            return ok(Value::Bool(false));
        }
        match crate::sys::wait_change(pid, block) {
            Ok(None) => ok(Value::Bool(false)),
            Ok(Some((kind, number))) => {
                if kind < 2 {
                    // Taken away here, so its `Child` is not waited for again.
                    let kid = self.io.children.borrow_mut().remove(&pid).expect("looked at above");
                    self.copied(kid.copies);
                }
                for (slot, value) in cells_of(ended).cells().iter().zip([kind, number]) {
                    *slot.borrow_mut() = Value::Int(IntTy::Long, i128::from(value));
                }
                ok(Value::Bool(true))
            }
            Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
        }
    }

    #[cfg(windows)]
    fn wait_change(&mut self, pid: i64, block: bool, ended: &Value) -> Value {
        if !block {
            return self.try_reap(pid, ended);
        }
        let (kind, number) = self.reap(pid);
        for (slot, value) in cells_of(ended).cells().iter().zip([kind, number]) {
            *slot.borrow_mut() = Value::Int(IntTy::Long, i128::from(value));
        }
        ok(Value::Bool(true))
    }

    /// `System.detach`: the program is let go of. A thread waits for it and takes it away, and
    /// writes what it wrote to an output it shares with the run straight to the output of the
    /// process, since the run may have ended by then.
    fn detach_child(&mut self, pid: i64, at: Span) -> Res<()> {
        let Some(kid) = self.io.children.borrow_mut().remove(&pid) else { return Ok(()) };
        let Kid { mut child, copies } = kid;
        beside(at, "a program let go of", move || {
            let _ = child.wait();
            for (copy, err) in copies {
                let bytes = copy.join().unwrap_or_default();
                let _ = match err {
                    true => std::io::stderr().write_all(&bytes),
                    false => std::io::stdout().write_all(&bytes),
                };
            }
        })?;
        Ok(())
    }

    /// `await System.waitAsync(pid, read token, ref ended)`: a thread waits for the end of the
    /// program without taking it away while this fiber gives the turn away; a cancel ends the
    /// wait, and leaves the program to whoever stops it.
    fn wait_async(&mut self, args: &'a [Expr], frame: &mut Frame) -> Res<Value> {
        let at = args[0].span;
        let Value::Int(_, pid) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker makes it a number") };
        let source = self.token(&args[1], frame)?;
        let ended = owned(self.expr(&args[2], frame)?);
        let value = 'waited: {
            if source.as_ref().is_some_and(|source| source.borrow().cancelled) {
                break 'waited failed(io_cancelled());
            }
            let (id, done) = self.work(at)?;
            let pid = pid as i64;
            beside(at, "waiting for a program", move || {
                wait_unreaped(pid);
                done.tell(id);
            })?;
            if self.wait_for(Outside::Work(id), source.as_ref(), at)? {
                break 'waited failed(io_cancelled());
            }
            let (kind, number) = self.reap(pid);
            for (slot, value) in cells_of(&ended).cells().iter().zip([kind, number]) {
                *slot.borrow_mut() = Value::Int(IntTy::Long, i128::from(value));
            }
            ok(Value::Void)
        };
        Ok(self.ended_task(value, at))
    }

    /// The calls of the system under `Signals` and `SignalListener` (see `signals.rs`). A wait for
    /// a signal is a piece of work the relay of the signals tells the scheduler of, so the other
    /// tasks run meanwhile, with `next` as with `nextAsync`; a cancel ends the wait, and a signal
    /// that comes later stays for the next call.
    fn signals(&mut self, call: SystemCall, args: &'a [Expr], frame: &mut Frame) -> Res<Value> {
        let at = args[0].span;
        let Value::Int(_, number) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker makes it a number") };
        match call {
            SystemCall::SignalListen => match crate::signals::listen(number as u32) {
                Ok(id) => Ok(Value::Int(IntTy::Long, i128::from(id))),
                Err(error) => Err(Diag::panic(at, format!("the system refused to listen for signals: {error}")).into()),
            },
            SystemCall::SignalStop => {
                crate::signals::stop(number as u64);
                Ok(Value::Void)
            }
            SystemCall::SignalRaise => {
                // What was printed goes out first: a signal that ends the program does not lose it.
                self.flush_out()?;
                crate::signals::raise_kind(number as usize);
                Ok(Value::Void)
            }
            SystemCall::SignalNumber => Ok(Value::Int(IntTy::Int, i128::from(crate::signals::number(number as usize)))),
            _ => {
                let id = number as u64;
                let source = match call {
                    SystemCall::SignalNextAsync => self.token(&args[1], frame)?,
                    _ => None,
                };
                let kind = loop {
                    if source.as_ref().is_some_and(|source| source.borrow().cancelled) {
                        break None;
                    }
                    let (work, done) = self.work(at)?;
                    if let Some(kind) = crate::signals::take_or_wait(id, work, done) {
                        break Some(kind);
                    }
                    if self.wait_for(Outside::Work(work), source.as_ref(), at)? {
                        crate::signals::forget_waiter(id);
                        break None;
                    }
                };
                if call == SystemCall::SignalNext {
                    return Ok(Value::Int(IntTy::Long, i128::from(kind.expect("only a token cancels"))));
                }
                let value = match kind {
                    Some(kind) => {
                        let into = owned(self.expr(&args[2], frame)?);
                        if let Some(slot) = cells_of(&into).cells().first() {
                            *slot.borrow_mut() = Value::Int(IntTy::Long, i128::from(kind));
                        }
                        ok(Value::Void)
                    }
                    None => failed(cancelled()),
                };
                Ok(self.ended_task(value, at))
            }
        }
    }

    /// The calls of the system under `DirectoryRoot` (see `root.rs`), and `System.openTemp`: a
    /// path is walked under the handle of the root, and what is opened is a reader or a writer
    /// as `File` gives them.
    fn rooted(&mut self, call: SystemCall, args: &'a [Expr], frame: &mut Frame) -> Res<Value> {
        let mut values = Vec::new();
        for arg in args {
            values.push(owned(self.expr(arg, frame)?));
        }
        let number = |at: usize| match &values[at] {
            Value::Int(_, number) => *number as i64,
            _ => unreachable!("the checker makes it a number"),
        };
        let text = |at: usize| match &values[at] {
            Value::Str(text) => text.to_string(),
            _ => unreachable!("the checker makes it text"),
        };
        let flag = |at: usize| matches!(values[at], Value::Bool(true));
        let done = |result: std::io::Result<Value>| match result {
            Ok(value) => ok(value),
            Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
        };
        let reader = |file: std::fs::File| Value::Reader(Rc::new(RefCell::new(Reader { file: Some(FileBlock::new(file)), net: None, pipe: None, done: 0, seekable: true })));
        let writer = |file: std::fs::File, seekable: bool, both: bool| Value::Writer(Rc::new(RefCell::new(Writer { sink: Sink::File(Some(file)), buffer: Vec::new(), failed: None, seekable, pipe: false, both })));
        let paths: Vec<Rc<String>> = call.error_paths().iter().map(|&at| match &values[at] {
            Value::Str(path) => path.clone(),
            _ => unreachable!("the checker makes a path text"),
        }).collect();
        Ok(failed_at(match call {
            SystemCall::RootClose => {
                crate::root::close(number(0));
                Value::Void
            }
            SystemCall::OpenTemp => match text(0).contains('\0') {
                true => failed(io_cause(None, Some(crate::sys::NOT_FOUND))),
                false => done(crate::sys::open_temp(&text(0)).map(|file| writer(file, true, true))),
            },
            SystemCall::RootOpen => done(crate::root::open(number(0), &text(1)).map(|handle| Value::Int(IntTy::Long, i128::from(handle)))),
            SystemCall::RootReader => done(crate::root::reader(number(0), &text(1), flag(2)).map(reader)),
            SystemCall::RootWriter => done(crate::root::writer(number(0), &text(1), number(2)).map(|file| writer(file, number(2) != 2, false))),
            SystemCall::RootStatus => done(crate::root::status(number(0), &text(1), flag(2)).map(|fields| {
                for (slot, value) in cells_of(&values[3]).cells().iter().zip(fields) {
                    *slot.borrow_mut() = Value::Int(IntTy::Long, value);
                }
                Value::Void
            })),
            SystemCall::RootList => done(crate::root::list(number(0), &text(1)).map(|mut found| {
                found.sort();
                let (Value::List(into), Value::List(kinds)) = (&values[2], &values[3]) else { unreachable!("the checker makes them lists") };
                into.cells_mut().extend(found.iter().map(|(name, _)| cell(Value::Str(Rc::new(crate::names::text_of(name))))));
                kinds.cells_mut().extend(found.iter().map(|(_, kind)| cell(Value::Int(IntTy::Byte, i128::from(*kind)))));
                Value::Void
            })),
            SystemCall::RootMake => done(crate::root::make(number(0), &text(1)).map(|()| Value::Void)),
            _ => done(crate::root::remove(number(0), &text(1), flag(2)).map(|()| Value::Void)),
        }, &paths))
    }

    /// The calls of the system under `DirectoryWatcher` (see `watch.rs`). A wait for a change is a
    /// piece of work the side of the system tells the scheduler of, so the other tasks run
    /// meanwhile, with `next` as with `nextAsync`; a cancel ends the wait of `nextAsync`, and a
    /// change that comes later stays for the next call.
    fn watching(&mut self, call: SystemCall, args: &'a [Expr], frame: &mut Frame) -> Res<Value> {
        let at = args[0].span;
        let Value::Int(_, number) = strip(self.expr(&args[0], frame)?) else { unreachable!("the checker makes it a number") };
        let id = number as u64;
        match call {
            SystemCall::WatchStop => {
                crate::watch::stop(id);
                Ok(Value::Void)
            }
            SystemCall::WatchNext => {
                let block = matches!(strip(self.expr(&args[1], frame)?), Value::Bool(true));
                let (Value::List(names), Value::List(kinds)) = (owned(self.expr(&args[2], frame)?), owned(self.expr(&args[3], frame)?)) else {
                    unreachable!("the checker makes them lists")
                };
                if block {
                    loop {
                        let (work, done) = self.work(at)?;
                        if crate::watch::ready_or_wait(id, work, done) {
                            break;
                        }
                        self.wait_for(Outside::Work(work), None, at)?;
                    }
                }
                Ok(match crate::watch::take(id) {
                    Some(changes) => {
                        let mut names = names.cells_mut();
                        let mut kinds = kinds.cells_mut();
                        for (kind, name) in changes {
                            names.push(cell(Value::Str(Rc::new(crate::names::text_of(&name)))));
                            kinds.push(cell(Value::Int(IntTy::Byte, i128::from(kind))));
                        }
                        ok(Value::Void)
                    }
                    None => failed(io_cause(None, Some(crate::sys::NOT_FOUND))),
                })
            }
            _ => {
                let source = self.token(&args[1], frame)?;
                let ready = loop {
                    if source.as_ref().is_some_and(|source| source.borrow().cancelled) {
                        break false;
                    }
                    let (work, done) = self.work(at)?;
                    if crate::watch::ready_or_wait(id, work, done) {
                        break true;
                    }
                    if self.wait_for(Outside::Work(work), source.as_ref(), at)? {
                        crate::watch::forget_waiter(id);
                        break false;
                    }
                };
                let value = match ready {
                    true => ok(Value::Void),
                    false => failed(cancelled()),
                };
                Ok(self.ended_task(value, at))
            }
        }
    }

    /// The calls of the system under `UdpSocket` and `SocketAddress`. A socket is the number of a
    /// socket of the system, made by `System.udpBind` and closed by `System.closeSocket`; it does not
    /// block, so a call whose socket is not ready gives the turn away until it is, as a `TcpStream`
    /// does, and a token is looked at before the work. A datagram is received into a block one byte
    /// longer than the buffer: one that fills it did not fit. An async call gives a task that has
    /// ended, which the module awaits where it is written.
    fn datagrams(&mut self, call: SystemCall, args: &'a [Expr], frame: &mut Frame) -> Res<Value> {
        let at = args[0].span;
        let is_async = matches!(call, SystemCall::UdpSendAsync | SystemCall::UdpReceiveAsync | SystemCall::LookupAsync);
        let given = if is_async { &args[..args.len() - 1] } else { args };
        let mut values = Vec::new();
        for arg in given {
            values.push(owned(self.expr(arg, frame)?));
        }
        let source = match is_async {
            true => self.token(&args[args.len() - 1], frame)?,
            false => None,
        };
        let number = |at: usize| match &values[at] {
            Value::Int(_, number) => *number,
            _ => unreachable!("the checker makes it a number"),
        };
        let flag = |at: usize| matches!(values[at], Value::Bool(true));
        let address = |at: usize| crate::net::address_of(flag(at), number(at + 1) as u64, number(at + 2) as u64, number(at + 3) as u16, number(at + 4) as u32);
        let io_failed = |error: std::io::Error| {
            let error = crate::net::udp_error(error);
            failed(io_cause(Some(&error), error.raw_os_error()))
        };
        let put = |into: &Value, numbers: &[u64]| {
            for (slot, value) in cells_of(into).cells().iter().zip(numbers) {
                *slot.borrow_mut() = Value::Int(IntTy::Ulong, i128::from(*value));
            }
        };
        let fd = || number(0) as crate::sys::RawFd;
        // SAFETY: the number is that of a socket `System.udpBind` made, which the `UdpSocket` of the
        // program owns and closes once, with `System.closeSocket`; this one is never closed.
        let socket = || std::mem::ManuallyDrop::new(unsafe { crate::sys::udp_of_fd(fd()) });
        let cancelled = source.as_ref().is_some_and(|source| source.borrow().cancelled);
        let value = match call {
            SystemCall::UdpBind => match crate::net::udp_bind(address(0)) {
                Ok(socket) => ok(Value::Int(IntTy::Long, i128::from(crate::sys::udp_fd(socket)))),
                Err(error) => io_failed(error),
            },
            SystemCall::UdpConnect => match socket().connect(address(1)) {
                Ok(()) => {
                    crate::net::udp_connected(&socket());
                    ok(Value::Void)
                }
                Err(error) => io_failed(error),
            },
            SystemCall::UdpSend | SystemCall::UdpSendAsync if cancelled => failed(io_cancelled()),
            SystemCall::UdpSend | SystemCall::UdpSendAsync => {
                let bytes = byte_values(&values[1]);
                let to = flag(2).then(|| address(3));
                let socket = socket();
                loop {
                    let sent = match to {
                        Some(to) => socket.send_to(&bytes, to),
                        None => socket.send(&bytes),
                    };
                    match sent {
                        Ok(_) => break ok(Value::Void),
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            if self.wait_for(Outside::Socket(fd(), true), source.as_ref(), at)? {
                                break failed(io_cancelled());
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(error) => break io_failed(error),
                    }
                }
            }
            SystemCall::UdpReceive | SystemCall::UdpReceiveAsync if cancelled => failed(io_cancelled()),
            SystemCall::UdpReceive | SystemCall::UdpReceiveAsync => {
                let cells = cells_of(&values[1]);
                let mut block = vec![0u8; cells.len() + 1];
                let socket = socket();
                let peek = flag(3);
                loop {
                    let got = match peek {
                        true => socket.peek_from(&mut block),
                        false => socket.recv_from(&mut block),
                    };
                    match got {
                        Ok((got, _)) if got > cells.len() => break failed(io_cause(None, Some(crate::sys::MESSAGE_TOO_LONG))),
                        Ok((got, from)) => {
                            cells.put_bytes(&block[..got]);
                            let [v6, high, low, port, scope] = crate::net::bits_of(from);
                            put(&values[2], &[got as u64, v6, high, low, port, scope]);
                            break ok(Value::Void);
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            if self.wait_for(Outside::Socket(fd(), false), source.as_ref(), at)? {
                                break failed(io_cancelled());
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(error) => break io_failed(error),
                    }
                }
            }
            SystemCall::SocketName | SystemCall::StreamName => {
                let remote = flag(1);
                let found = match &values[0] {
                    Value::Socket(stream) if remote => stream.peer_addr(),
                    Value::Socket(stream) => stream.local_addr(),
                    _ if remote => socket().peer_addr(),
                    _ => socket().local_addr(),
                };
                match found {
                    Ok(found) => {
                        put(&values[2], &crate::net::bits_of(found));
                        Value::Bool(true)
                    }
                    Err(_) => Value::Bool(false),
                }
            }
            SystemCall::StreamOption => {
                let Value::Socket(stream) = &values[0] else { unreachable!("the checker makes it a stream") };
                let done = match number(1) {
                    // A side that is closed already, or a connection the other side broke off, has
                    // nothing left to close (1965).
                    0 => match stream.shutdown(std::net::Shutdown::Write) {
                        Err(error) if error.kind() == std::io::ErrorKind::NotConnected => Ok(()),
                        done => done,
                    },
                    1 => stream.set_nodelay(number(2) != 0),
                    _ => crate::sys::keep_alive(stream, u32::try_from(number(2)).unwrap_or(u32::MAX)),
                };
                match done {
                    Ok(()) => ok(Value::Void),
                    Err(error) => io_failed(error),
                }
            }
            SystemCall::CloseSocket => {
                // SAFETY: as above; the `UdpSocket` of the program is let go of here, once.
                drop(unsafe { crate::sys::udp_of_fd(fd()) });
                Value::Void
            }
            SystemCall::UdpAdopt => match crate::net::udp_adopt(fd()) {
                Ok(v6) => ok(Value::Bool(v6)),
                Err(error) => io_failed(error),
            },
            SystemCall::InterfaceIndex => {
                let Value::Str(name) = &values[0] else { unreachable!("the checker makes the name text") };
                Value::Int(IntTy::Uint, i128::from(crate::sys::interface_index(&name.to_string())))
            }
            SystemCall::Lookup | SystemCall::LookupAsync if cancelled => failed(io_cancelled()),
            SystemCall::Lookup | SystemCall::LookupAsync => {
                let Value::Str(host) = &values[0] else { unreachable!("the checker makes the host text") };
                let host = host.to_string();
                let found = match is_async {
                    false => Some(crate::net::lookup(&host)),
                    true => {
                        let (id, done) = self.work(at)?;
                        let slot = std::sync::Arc::new(Mutex::new(None));
                        let kept = slot.clone();
                        beside(at, "looking up a host", move || {
                            let found = crate::net::lookup(&host);
                            *kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(found);
                            done.tell(id);
                        })?;
                        match self.wait_for(Outside::Work(id), source.as_ref(), at)? {
                            true => None,
                            false => slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take(),
                        }
                    }
                };
                match found {
                    None => failed(io_cancelled()),
                    Some(None) => failed(io_host_not_found()),
                    Some(Some(found)) => {
                        let Value::List(into) = &values[1] else { unreachable!("the checker makes it a list") };
                        for ip in found {
                            let [v6, high, low, _, _] = crate::net::bits_of(std::net::SocketAddr::new(ip, 0));
                            into.cells_mut().extend([v6, high, low].iter().map(|value| cell(Value::Int(IntTy::Ulong, i128::from(*value)))));
                        }
                        ok(Value::Void)
                    }
                }
            }
            _ => unreachable!("only the calls of datagrams come here"),
        };
        Ok(match is_async {
            true => self.ended_task(value, at),
            false => value,
        })
    }

    /// `System.run`: starts the program at the path and waits for it to end. What was printed
    /// goes out first. Where its output and its standard error are this run's, the program writes
    /// into pipes whose bytes are copied, as they come, to the output and the standard error of
    /// the run (or into the text, for its output when it is kept), since those need not be the
    /// streams of the process; a file, nothing or the end of a pipe it gets as they are. Its input
    /// is that of the process, nothing, a file, or the text, written by a thread of its own while
    /// the output is read.
    fn run_child(&mut self, values: Vec<Value>) -> Res<Value> {
        use std::io::Read;
        let text = |at: usize| match &values[at] {
            Value::Str(text) => text.to_string(),
            _ => unreachable!("the checker makes it text"),
        };
        let mut command = command_of(&values);
        let ways = ways_of(&values[7]);
        let streams = match Streams::of(&ways, &texts_of(&values[9]), None) {
            Ok(streams) => streams,
            Err(error) => return Ok(failed(io_cause(Some(&error), error.raw_os_error()))),
        };
        let Streams { input, output, error, out_pipe, err_pipe } = streams;
        command.stdin(input).stdout(output).stderr(error);
        // Its group, its session and the terminal it is put in front at (2023, 2024, 2034).
        let tty = match crate::sys::grouped(&mut command, &ways) {
            Ok(tty) => tty,
            Err(error) => return Ok(failed(io_cause(Some(&error), error.raw_os_error()))),
        };
        let fed = text(8);
        let capture = matches!(values[10], Value::Bool(true));
        self.flush_out()?;
        let _ = self.io.world.borrow_mut().err.flush();
        let spawned = command.spawn();
        // The ends the program writes into are let go of here, so that their reader sees the end
        // once the program has ended.
        drop(command);
        drop(tty);
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                let error = crate::sys::not_started(error, &values[2]);
                return Ok(failed(io_cause(Some(&error), error.raw_os_error())));
            }
        };
        let feed = child.stdin.take();
        let mut kept_out = Vec::new();
        {
            let mut world = self.io.world.borrow_mut();
            let err: &mut (dyn Write + Send) = &mut *world.err;
            let mut out = self.io.out.borrow_mut();
            std::thread::scope(|scope| {
                if let Some(mut feed) = feed {
                    // A program that ends before it reads all of it is no error.
                    scope.spawn(move || {
                        let _ = feed.write_all(fed.as_bytes());
                    });
                }
                if let Some(mut err_pipe) = err_pipe {
                    scope.spawn(move || {
                        let mut block = [0u8; 65536];
                        while let Ok(got) = err_pipe.read(&mut block) {
                            if got == 0 || err.write_all(&block[..got]).and_then(|()| err.flush()).is_err() {
                                break;
                            }
                        }
                    });
                }
                if let Some(mut out_pipe) = out_pipe {
                    match capture {
                        true => {
                            let _ = out_pipe.read_to_end(&mut kept_out);
                        }
                        false => {
                            let mut block = [0u8; 65536];
                            while let Ok(got) = out_pipe.read(&mut block) {
                                if got == 0 || out.write_all(&block[..got]).and_then(|()| out.flush()).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                }
            });
        }
        let ended = match child.wait() {
            Ok(status) => status,
            Err(error) => return Ok(failed(io_cause(Some(&error), error.raw_os_error()))),
        };
        // What it wrote, kept where it is UTF-8; otherwise where the first byte that is not.
        let mut bad = -1;
        if capture {
            let Value::Borrow(slot) = &values[11] else { unreachable!("the checker makes it a `ref string`") };
            match String::from_utf8(kept_out) {
                Ok(text) => *behind_borrows(slot.clone()).borrow_mut() = Value::Str(Rc::new(text)),
                Err(error) => bad = i64::try_from(error.utf8_error().valid_up_to()).unwrap_or(i64::MAX),
            }
        }
        let (kind, number) = ended_as(ended);
        let fields = cells_of(&values[12]);
        for (slot, value) in fields.cells().iter().zip([kind, number, bad]) {
            *slot.borrow_mut() = Value::Int(IntTy::Long, i128::from(value));
        }
        Ok(ok(Value::Void))
    }

    /// The methods of a `StreamReader` and a `StreamWriter`.
    /// A method of a reader or a writer. `token`: the async method was given one, which is
    /// looked at after the arguments, before the work.
    fn stream(&mut self, call: StreamCall, recv: &'a Expr, args: &'a [Expr], token: Option<&'a Expr>, at: Span, frame: &mut Frame) -> Res<Value> {
        let stream = owned(self.expr(recv, frame)?);
        self.stream_call(call, stream, recv, args, token, false, at, frame)
    }

    /// `stream.call(args)` on the stream `recv` gave; `away` for the async method of a writer.
    #[allow(clippy::too_many_arguments)]
    fn stream_call(&mut self, call: StreamCall, stream: Value, recv: &'a Expr, args: &'a [Expr], token: Option<&'a Expr>, away: bool, at: Span, frame: &mut Frame) -> Res<Value> {
        if call == StreamCall::IsTerminal {
            use std::io::IsTerminal;
            let world = self.io.world.borrow();
            let terminal = match &stream {
                Value::Reader(reader) => match (&reader.borrow().file, &reader.borrow().pipe) {
                    (Some(block), _) => block.file.is_terminal(),
                    (_, Some(pipe)) => pipe.terminal,
                    _ => reader.borrow().is_stdin() && world.input_is_terminal,
                },
                Value::Writer(writer) => match &writer.borrow().sink {
                    Sink::File(file) => !writer.borrow().pipe && file.as_ref().is_some_and(|file| file.is_terminal()),
                    Sink::Stdout => world.output_is_terminal,
                    Sink::Stderr => world.err_is_terminal,
                },
                _ => unreachable!("the checker makes it a stream"),
            };
            return Ok(Value::Bool(terminal));
        }
        if call == StreamCall::Position {
            return Ok(self.position(&stream));
        }
        if call == StreamCall::OpenReader {
            let Value::Writer(writer) = &stream else { unreachable!("the checker makes it a writer") };
            let writer = writer.borrow();
            return Ok(match (&writer.sink, writer.both) {
                (Sink::File(Some(file)), true) => match crate::sys::reader_of(file) {
                    Ok(file) => {
                        let mut block = FileBlock::new(file);
                        block.place = Some(0);
                        ok(Value::Reader(Rc::new(RefCell::new(Reader { file: Some(block), net: None, pipe: None, done: 0, seekable: true }))))
                    }
                    Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
                },
                // Not a file opened to be read too.
                _ => failed(Value::Enum("std.IoError".into(), 15, Rc::new(Vec::new()))),
            });
        }
        if let Value::Reader(reader) = &stream {
            if matches!(call, StreamCall::ReadLine | StreamCall::ReadLineBytes | StreamCall::ReadText | StreamCall::ReadBytes | StreamCall::ReadSome | StreamCall::Lines | StreamCall::Fill | StreamCall::Buffered) {
                self.input_held(reader, matches!(call, StreamCall::Fill | StreamCall::Buffered), at)?;
            }
        }
        if let (StreamCall::Fill | StreamCall::Buffered, Value::Reader(reader)) = (call, &stream) {
            return match call {
                StreamCall::Fill => {
                    let source = match token {
                        Some(token) => self.token(token, frame)?,
                        None => None,
                    };
                    let base = self.input_base(reader);
                    self.reader_fill(reader, base, source.as_ref(), recv.span)
                }
                _ => {
                    let bytes = {
                        let held = reader.borrow();
                        match (&held.file, &held.net) {
                            (Some(file), _) => Some(file.buffer().to_vec()),
                            (_, Some(net)) => Some(net.block[net.at..].to_vec()),
                            _ => None,
                        }
                    };
                    let bytes = bytes.unwrap_or_else(|| self.input_do(reader, |input| input.buffer().to_vec()));
                    Ok(Value::Slice(Items::of_bytes(Kind::Int(IntTy::Byte), bytes)))
                }
            };
        }
        if let Value::Reader(reader) = &stream {
            if reader.borrow().net.is_some() && call != StreamCall::Lines {
                let (slot, cells) = match call {
                    StreamCall::ReadLine | StreamCall::ReadLineBytes => match self.expr(&args[0], frame)? {
                        Value::Borrow(slot) => (Some(behind_borrows(slot)), Items::of(Vec::new())),
                        _ => unreachable!("the checker makes the line a `ref string` or a `ref List<byte>`"),
                    },
                    StreamCall::ReadBytes | StreamCall::ReadSome => (None, cells_of(&owned(self.expr(&args[0], frame)?))),
                    _ => (None, Items::of(Vec::new())),
                };
                let source = match token {
                    Some(token) => self.token(token, frame)?,
                    None => None,
                };
                if source.as_ref().is_some_and(|source| source.borrow().cancelled) {
                    return Ok(failed(io_cancelled()));
                }
                return self.net_read(call, reader, slot.as_ref(), &cells, source.as_ref(), recv.span);
            }
        }
        match (call, stream) {
            (StreamCall::ReadLine | StreamCall::ReadLineBytes, Value::Reader(reader)) => {
                let Value::Borrow(slot) = self.expr(&args[0], frame)? else { unreachable!("the checker makes the line a `ref string` or a `ref List<byte>`") };
                if self.cancelled(token, frame)? {
                    return Ok(failed(io_cancelled()));
                }
                self.read_line(&reader, &behind_borrows(slot), call == StreamCall::ReadLine, recv.span)
            }
            (StreamCall::ReadText, Value::Reader(reader)) => {
                if self.cancelled(token, frame)? {
                    return Ok(failed(io_cancelled()));
                }
                let mut bytes = Vec::new();
                let start = reader.borrow().done;
                let read = self.reading(&reader, |source| source.read_to_end(&mut bytes))?;
                reader.borrow_mut().done += bytes.len() as u64;
                Ok(match read {
                    Ok(_) => text_read(bytes, start),
                    Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
                })
            }
            (StreamCall::Lines, Value::Reader(reader)) => Ok(Value::Lines(Rc::new(RefCell::new(Lines { reader, done: false })))),
            (StreamCall::ReadBytes, Value::Reader(reader)) => {
                let cells = cells_of(&owned(self.expr(&args[0], frame)?));
                if self.cancelled(token, frame)? {
                    return Ok(failed(io_cancelled()));
                }
                let mut bytes = vec![0u8; cells.len()];
                let mut got = 0;
                // As many as the buffer holds: fewer only at the end.
                let read = loop {
                    if got == bytes.len() {
                        break Ok(());
                    }
                    let step = self.reading(&reader, |source| source.read(&mut bytes[got..]))?;
                    match step {
                        Ok(0) => break Ok(()),
                        Ok(n) => got += n,
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(error) => break Err(error),
                    }
                };
                reader.borrow_mut().done += got as u64;
                cells.put_bytes(&bytes[..got]);
                Ok(match read {
                    Ok(()) => ok(Value::Int(IntTy::Nint, got as i128)),
                    Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
                })
            }
            // What the block holds, or one read of the system when it is empty.
            (StreamCall::ReadSome, Value::Reader(reader)) => {
                let cells = cells_of(&owned(self.expr(&args[0], frame)?));
                if self.cancelled(token, frame)? {
                    return Ok(failed(io_cancelled()));
                }
                let mut bytes = vec![0u8; cells.len()];
                let read = loop {
                    if bytes.is_empty() {
                        break Ok(0);
                    }
                    let step = self.reading(&reader, |source| source.read(&mut bytes))?;
                    match step {
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        other => break other,
                    }
                };
                Ok(match read {
                    Ok(got) => {
                        reader.borrow_mut().done += got as u64;
                        cells.put_bytes(&bytes[..got]);
                        ok(Value::Int(IntTy::Nint, got as i128))
                    }
                    Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
                })
            }
            (StreamCall::WriteBytes | StreamCall::WritePieces, Value::Writer(writer)) => {
                let given = owned(self.expr(&args[0], frame)?);
                let bytes = match call {
                    StreamCall::WriteBytes => byte_values(&given),
                    // The pieces one after another, as one write: the interpreter's writer copies
                    // them into its block or writes them as one run.
                    _ => {
                        let Value::List(pieces) = &given else { unreachable!("the checker makes it a list") };
                        pieces.cells().iter().flat_map(|piece| byte_values(&owned(piece.borrow().clone()))).collect()
                    }
                };
                if self.cancelled(token, frame)? {
                    return Ok(failed(io_cancelled()));
                }
                self.write_out(&writer, &bytes, false, away, at)
            }
            (StreamCall::Write | StreamCall::WriteLine, Value::Writer(writer)) => {
                let value = self.expr(&args[0], frame)?;
                if self.cancelled(token, frame)? {
                    return Ok(failed(io_cancelled()));
                }
                let mut text = self.show(&value, false, args[0].span)?;
                if call == StreamCall::WriteLine {
                    text.push('\n');
                }
                self.write_out(&writer, text.as_bytes(), false, away, at)
            }
            (StreamCall::Flush, Value::Writer(writer)) => {
                if self.cancelled(token, frame)? {
                    return Ok(failed(io_cancelled()));
                }
                self.write_out(&writer, &[], true, away, at)
            }
            (StreamCall::SyncData | StreamCall::Sync, Value::Writer(writer)) => {
                if self.cancelled(token, frame)? {
                    return Ok(failed(io_cancelled()));
                }
                self.sync_writer(&writer, call == StreamCall::SyncData)
            }
            (StreamCall::SetLength, Value::Writer(writer)) => {
                let Value::Int(_, length) = owned(self.expr(&args[0], frame)?) else { unreachable!("the checker makes it a `long`") };
                if self.cancelled(token, frame)? {
                    return Ok(failed(io_cancelled()));
                }
                self.set_length(&writer, length as i64)
            }
            // The lock of the file (1979); `unlockAsync` of a writer looks at its token first.
            (call, stream) if call.locks() => {
                if self.cancelled(token, frame)? {
                    return Ok(failed(io_cancelled()));
                }
                self.lock_stream(call, &stream)
            }
            (StreamCall::Seek, stream) => {
                let Value::Enum(_, kind, fields) = owned(self.expr(&args[0], frame)?) else { unreachable!("the checker makes it a `SeekFrom`") };
                if self.cancelled(token, frame)? {
                    return Ok(failed(io_cancelled()));
                }
                let Value::Int(_, offset) = *fields[0].borrow() else { unreachable!("a `SeekFrom` holds a `long`") };
                self.seek(stream, kind, offset as i64)
            }
            (StreamCall::Close, Value::Writer(writer)) => {
                let result = self.write_out(&writer, &[], true, away, at)?;
                let mut writer = writer.borrow_mut();
                // The buffer is written, or its error is in `result`: nothing is left to do
                // when it ends.
                writer.buffer.clear();
                writer.failed.get_or_insert(Value::Void);
                writer.sink = Sink::File(None);
                Ok(result)
            }
            _ => unreachable!("the checker gives each method its stream"),
        }
    }

    /// `stream.lock()` and the others (1979): the file of the stream locked through the system,
    /// as compiled code locks it. The input of the program, a standard stream and the pipe of
    /// another program are `NotAFile`. A writer writes what its buffer holds before it lets its
    /// lock go (1985); the lock goes also when that fails, and the error is given.
    fn lock_stream(&mut self, call: StreamCall, stream: &Value) -> Res<Value> {
        let kind = match call {
            StreamCall::Lock => 0,
            StreamCall::LockShared => 1,
            StreamCall::TryLock => 2,
            StreamCall::TryLockShared => 3,
            _ => 4,
        };
        let not_a_file = || failed(io_not_a_file());
        let flushed = match stream {
            Value::Writer(writer) if kind == 4 && matches!(writer.borrow().sink, Sink::File(Some(_))) && !writer.borrow().pipe => Some(self.write_stream(writer, &[], true)?),
            _ => None,
        };
        let locked = match stream {
            Value::Reader(reader) => {
                let reader = reader.borrow();
                match (&reader.file, &reader.net) {
                    (Some(block), None) if crate::sys::disk_file(&block.file) => crate::sys::lock_file(&block.file, kind),
                    _ => return Ok(not_a_file()),
                }
            }
            Value::Writer(writer) => {
                let writer = writer.borrow();
                match &writer.sink {
                    Sink::File(Some(file)) if !writer.pipe && crate::sys::disk_file(file) => crate::sys::lock_file(file, kind),
                    _ => return Ok(not_a_file()),
                }
            }
            _ => unreachable!("the checker makes it a stream"),
        };
        if let Some(flushed) = flushed {
            if matches!(&flushed, Value::Enum(_, 1, _)) {
                return Ok(flushed);
            }
        }
        Ok(match locked {
            Ok(got) if kind == 2 || kind == 3 => ok(Value::Bool(got)),
            Ok(_) => ok(Value::Void),
            Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
        })
    }

    /// `writer.syncData()` (`data`) and `writer.sync()`: what the buffer holds is written, then
    /// the system puts the file on the disk. A standard stream or the input of another program
    /// is written and is `InvalidInput`. A sync that failed is the writer's error from then on:
    /// the system may have let go of what it could not write, so a later sync that succeeds
    /// would not mean it is on the disk.
    fn sync_writer(&mut self, writer: &Rc<RefCell<Writer>>, data: bool) -> Res<Value> {
        let (file_of_writer, cause) = {
            let writer = writer.borrow();
            (matches!(writer.sink, Sink::File(_)) && !writer.pipe, writer.failed.clone())
        };
        if let Some(cause) = cause {
            return Ok(failed(cause));
        }
        let flushed = self.write_stream(writer, &[], true)?;
        if !file_of_writer || matches!(&flushed, Value::Enum(_, 1, _)) {
            return Ok(match file_of_writer {
                true => flushed,
                false if matches!(&flushed, Value::Enum(_, 1, _)) => flushed,
                false => failed(Value::Enum("std.IoError".into(), 15, Rc::new(Vec::new()))),
            });
        }
        let mut writer = writer.borrow_mut();
        let Sink::File(Some(file)) = &writer.sink else { unreachable!("a writer of a file") };
        Ok(match crate::sys::sync_file(file, data) {
            Ok(()) => ok(Value::Void),
            Err(error) => {
                let cause = io_cause(Some(&error), error.raw_os_error());
                writer.failed = Some(cause.clone());
                failed(cause)
            }
        })
    }

    /// `writer.setLength(n)`: what the buffer holds is written, then the file is cut to `n`
    /// bytes or made longer with zeros. A standard stream or the input of another program is
    /// `NotSeekable`; a length below 0 is `InvalidInput`.
    fn set_length(&mut self, writer: &Rc<RefCell<Writer>>, length: i64) -> Res<Value> {
        let io_variant = |at: usize| failed(Value::Enum("std.IoError".into(), at, Rc::new(Vec::new())));
        {
            let writer = writer.borrow();
            if !matches!(writer.sink, Sink::File(_)) || writer.pipe {
                return Ok(io_variant(17));
            }
            if let Some(cause) = &writer.failed {
                return Ok(failed(cause.clone()));
            }
        }
        if length < 0 {
            return Ok(io_variant(15));
        }
        let flushed = self.write_stream(writer, &[], true)?;
        if matches!(&flushed, Value::Enum(_, 1, _)) {
            return Ok(flushed);
        }
        let writer = writer.borrow();
        let Sink::File(Some(file)) = &writer.sink else { unreachable!("a writer of a file") };
        Ok(match crate::sys::set_length(file, length as u64) {
            Ok(()) => ok(Value::Void),
            Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
        })
    }

    /// `stream.position()`: where the next read or write starts (2075). A reader stands where
    /// its file does less what its block still holds, a writer where its file does and what its
    /// buffer holds further; nothing is moved or written. What `seek` cannot move has no place.
    fn position(&self, stream: &Value) -> Value {
        use std::io::Seek;
        let io_variant = |at: usize| failed(Value::Enum("std.IoError".into(), at, Rc::new(Vec::new())));
        let place = |at: std::io::Result<u64>, ahead: i128| match at {
            Ok(at) => ok(Value::Int(IntTy::Long, (i128::from(at) + ahead).clamp(0, i128::from(i64::MAX)))),
            Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
        };
        match stream {
            Value::Reader(reader) => {
                let mut reader = reader.borrow_mut();
                if !reader.seekable {
                    return io_variant(17);
                }
                let file = reader.file.as_mut().expect("a reader of a file");
                let held = file.buffer().len() as i128;
                match file.place {
                    Some(at) => place(Ok(at), -held),
                    None => place(file.file.stream_position(), -held),
                }
            }
            Value::Writer(writer) => {
                let mut writer = writer.borrow_mut();
                if !writer.seekable {
                    return io_variant(17);
                }
                if let Some(cause) = &writer.failed {
                    return failed(cause.clone());
                }
                let held = writer.buffer.len() as i128;
                let Sink::File(Some(file)) = &mut writer.sink else { unreachable!("a writer of a file") };
                place(file.stream_position(), held)
            }
            _ => unreachable!("the checker lets only a stream be asked"),
        }
    }

    /// `stream.seek(from)`: `kind` is the variant of `SeekFrom` (0 `Start`, 1 `End`, 2 `Current`).
    /// A writer writes what it holds first. A place before the start, or one past what a `long`
    /// holds, is `InvalidInput`; a stream that is not a file opened to seek is `NotSeekable`.
    fn seek(&mut self, stream: Value, kind: usize, offset: i64) -> Res<Value> {
        use std::io::Seek;
        let io_variant = |at: usize| failed(Value::Enum("std.IoError".into(), at, Rc::new(Vec::new())));
        let io_failed = |error: std::io::Error| failed(io_cause(Some(&error), error.raw_os_error()));
        let place = |base: Option<i64>| match base.and_then(|base| base.checked_add(offset)) {
            Some(at) if at >= 0 => Ok(at as u64),
            _ => Err(io_variant(15)),
        };
        match stream {
            Value::Reader(reader) => {
                let mut reader = reader.borrow_mut();
                if !reader.seekable {
                    return Ok(io_variant(17));
                }
                let reader = &mut *reader;
                let file = reader.file.as_mut().expect("a reader of a file");
                let base = match kind {
                    0 => Some(0),
                    1 => match file.get_ref().metadata() {
                        Ok(info) => i64::try_from(info.len()).ok(),
                        Err(error) => return Ok(io_failed(error)),
                    },
                    _ => i64::try_from(reader.done).ok(),
                };
                let at = match place(base) {
                    Ok(at) => at,
                    Err(value) => return Ok(value),
                };
                // Within the block, nothing is asked of the system, as compiled code does.
                // A reader `openReader` gave lets its block go each time, to read again what its
                // writer has written since (2074).
                let ahead = file.buffer().len() as u64;
                if file.place.is_none() && at >= reader.done && at - reader.done <= ahead {
                    file.consume((at - reader.done) as usize);
                } else if let Err(error) = file.seek(std::io::SeekFrom::Start(at)) {
                    return Ok(io_failed(error));
                }
                reader.done = at;
                Ok(ok(Value::Int(IntTy::Long, i128::from(at))))
            }
            Value::Writer(writer) => {
                if !writer.borrow().seekable {
                    return Ok(io_variant(17));
                }
                let flushed = self.write_stream(&writer, &[], true)?;
                if matches!(&flushed, Value::Enum(_, 1, _)) {
                    return Ok(flushed);
                }
                let mut writer = writer.borrow_mut();
                let Sink::File(Some(file)) = &mut writer.sink else { unreachable!("a writer of a file") };
                let base = match kind {
                    0 => Ok(0),
                    1 => file.metadata().map(|info| i64::try_from(info.len()).unwrap_or(i64::MAX)),
                    _ => file.stream_position().map(|at| i64::try_from(at).unwrap_or(i64::MAX)),
                };
                let at = match base {
                    Ok(base) => match place(Some(base)) {
                        Ok(at) => at,
                        Err(value) => return Ok(value),
                    },
                    Err(error) => return Ok(io_failed(error)),
                };
                Ok(match file.seek(std::io::SeekFrom::Start(at)) {
                    Ok(at) => ok(Value::Int(IntTy::Long, i128::from(at))),
                    Err(error) => io_failed(error),
                })
            }
            _ => unreachable!("the checker lets only a stream seek"),
        }
    }

    /// A read of the reader of a connection: what has come is received into its block, waiting
    /// for the connection when nothing has, until the block holds all the read needs (a whole
    /// line, the whole text, the bytes asked for, or anything for `readSome`); it is then taken.
    /// A cancel ends a wait, and what came stays in the block. `slot`: the line of `readLine`;
    /// `cells`: the buffer of `readBytes` and `readSome`.
    fn net_read(&mut self, call: StreamCall, reader: &Rc<RefCell<Reader>>, slot: Option<&Cell>, cells: &Items, source: Option<&Rc<RefCell<Cancel>>>, at: Span) -> Res<Value> {
        let put = |line: &str| {
            if let Some(slot) = slot {
                put_line(slot, line.as_bytes());
            }
        };
        let taken = loop {
            let ready = reader.borrow().net.as_ref().expect("a reader of a connection").ready(call, cells.len());
            match ready {
                Some(taken) => break taken,
                None => match self.net_fill(reader, source, at)? {
                    Ok(false) => {}
                    Ok(true) => return Ok(failed(io_cancelled())),
                    Err(error) => {
                        put("");
                        return Ok(failed(io_cause(Some(&error), error.raw_os_error())));
                    }
                },
            }
        };
        let mut held = reader.borrow_mut();
        let start = held.done;
        let net = held.net.as_mut().expect("a reader of a connection");
        let Some(count) = taken else {
            net.too_long = true;
            put("");
            return Ok(failed(io_line_too_long()));
        };
        let mut bytes = net.block[net.at..net.at + count].to_vec();
        net.at += count;
        held.done += count as u64;
        Ok(match call {
            StreamCall::ReadLine | StreamCall::ReadLineBytes if bytes.is_empty() => {
                put("");
                ok(Value::Bool(false))
            }
            StreamCall::ReadLineBytes => {
                if bytes.last() == Some(&b'\n') {
                    bytes.pop();
                    if bytes.last() == Some(&b'\r') {
                        bytes.pop();
                    }
                }
                put_line(slot.expect("a line is given"), &bytes);
                ok(Value::Bool(true))
            }
            StreamCall::ReadLine => {
                if bytes.last() == Some(&b'\n') {
                    bytes.pop();
                    if bytes.last() == Some(&b'\r') {
                        bytes.pop();
                    }
                }
                match std::str::from_utf8(&bytes) {
                    Ok(line) => {
                        put(line);
                        ok(Value::Bool(true))
                    }
                    Err(error) => {
                        put("");
                        failed(io_cause(None, None).invalid_text(start + error.valid_up_to() as u64))
                    }
                }
            }
            StreamCall::ReadText => text_read(bytes, start),
            _ => {
                cells.put_bytes(&bytes);
                ok(Value::Int(IntTy::Nint, count as i128))
            }
        })
    }

    /// What the block of the input a reader reads holds when a `fill` begins; `0` for a file or
    /// a connection, whose `fill` does not need it.
    fn input_base(&self, reader: &Rc<RefCell<Reader>>) -> usize {
        let elsewhere = reader.borrow().file.is_some() || reader.borrow().net.is_some();
        match elsewhere {
            true => 0,
            false => self.input_do(reader, |input| input.buffer().len()),
        }
    }

    /// `use` on the input a reader reads, which is neither a file nor a connection: the end of a
    /// pipe of another program, or the input of the program.
    fn input_do<T>(&self, reader: &Rc<RefCell<Reader>>, using: impl FnOnce(&mut crate::input::Input) -> T) -> T {
        let mut held = reader.borrow_mut();
        match held.pipe.as_mut() {
            Some(pipe) => using(&mut pipe.input),
            None => {
                drop(held);
                using(&mut self.io.input.borrow_mut())
            }
        }
    }

    /// `read` on what a reader that is not a connection reads through its block: a file, the
    /// end of a pipe, or the input of the program, after what was printed when that is a terminal.
    fn reading<T>(&mut self, reader: &Rc<RefCell<Reader>>, read: impl FnOnce(&mut dyn BufRead) -> std::io::Result<T>) -> Res<std::io::Result<T>> {
        {
            let mut held = reader.borrow_mut();
            let held = &mut *held;
            if let Some(file) = held.file.as_mut() {
                return Ok(read(file));
            }
            if let Some(pipe) = held.pipe.as_mut() {
                return Ok(read(&mut pipe.input));
            }
        }
        if self.io.world.borrow().input_is_terminal {
            self.flush_out()?;
        }
        Ok(read(&mut *self.io.input.borrow_mut()))
    }

    /// A read of the input by a task that does not hold it is a panic once a task holds it: the
    /// first that called `fill`, `buffered` or `consume` on it (`claim`), so the bytes of the
    /// block under a borrow do not change (choice 1746). Any other reader goes on.
    fn input_held(&self, reader: &Rc<RefCell<Reader>>, claim: bool, at: Span) -> Res<()> {
        if !reader.borrow().is_stdin() {
            return Ok(());
        }
        let mut input = self.io.input.borrow_mut();
        match input.holder {
            None if claim => input.holder = Some(self.me),
            Some(holder) if holder != self.me => {
                return Err(Diag::panic(at, "another task holds `Stdin`: the first that called `fill`, `buffered` or `consume` on it")
                    .note("the input is read by that task alone once it looks at its block")
                    .into());
            }
            _ => {}
        }
        Ok(())
    }

    /// `reader.consume(n)`: the first `n` bytes of the block are given out; more than it holds
    /// is a panic (1737).
    fn reader_consume(&mut self, recv: &'a Expr, count: &'a Expr, at: Span, frame: &mut Frame) -> Res<Value> {
        let Value::Reader(reader) = owned(self.expr(recv, frame)?) else { unreachable!("the checker calls `consume` on a reader") };
        let Value::Int(_, count) = strip(self.expr(count, frame)?) else { unreachable!("the checker makes the count a number") };
        self.input_held(&reader, true, at)?;
        let holds = {
            let held = reader.borrow();
            match (&held.file, &held.net) {
                (Some(file), _) => Some(file.buffer().len()),
                (_, Some(net)) => Some(net.block.len() - net.at),
                _ => None,
            }
        };
        let holds = holds.unwrap_or_else(|| self.input_do(&reader, |input| input.buffer().len()));
        if count < 0 || count > holds as i128 {
            return Err(Diag::panic(at, format!("`consume({count})` gives out more than the reader holds: it holds {holds} byte(s)"))
                .note("`buffered().length()` is what it holds")
                .into());
        }
        let count = count as usize;
        let given = {
            let mut held = reader.borrow_mut();
            let held = &mut *held;
            held.done += count as u64;
            match (&mut held.file, &mut held.net) {
                (Some(file), _) => {
                    file.consume(count);
                    true
                }
                (_, Some(net)) => {
                    net.at += count;
                    true
                }
                _ => false,
            }
        };
        if !given {
            self.input_do(&reader, |input| input.consume(count));
        }
        Ok(Value::Void)
    }

    /// `reader.fill()`: one more read behind what the block holds, `Ok(false)` at the end.
    /// `base`: what the block of the input held when the call began, so that what a thread
    /// read into it for the async call counts as the read.
    fn reader_fill(&mut self, reader: &Rc<RefCell<Reader>>, base: usize, source: Option<&Rc<RefCell<Cancel>>>, at: Span) -> Res<Value> {
        if source.is_some_and(|source| source.borrow().cancelled) || self.cut_now() {
            return Ok(failed(io_cancelled()));
        }
        if reader.borrow().net.is_some() {
            {
                let held = reader.borrow();
                let net = held.net.as_ref().expect("a reader of a connection");
                if net.too_long {
                    return Ok(failed(io_line_too_long()));
                }
                if net.ended {
                    return Ok(ok(Value::Bool(false)));
                }
                if net.block.len() - net.at >= net.limit {
                    return Ok(failed(io_too_long()));
                }
            }
            return Ok(match self.net_fill(reader, source, at)? {
                Ok(true) => failed(io_cancelled()),
                Ok(false) => ok(Value::Bool(!reader.borrow().net.as_ref().expect("a reader of a connection").ended)),
                Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
            });
        }
        let read = reader.borrow_mut().file.as_mut().map(|file| file.more());
        let read = match read {
            Some(read) => read,
            None => {
                if reader.borrow().is_stdin() && self.io.world.borrow().input_is_terminal {
                    self.flush_out()?;
                }
                self.input_do(reader, |input| input.more(base, STREAM_BUFFER))
            }
        };
        Ok(match read {
            Ok(Some(got)) => ok(Value::Bool(got > 0)),
            Ok(None) => failed(io_too_long()),
            Err(error) => failed(io_cause(Some(&error), error.raw_os_error())),
        })
    }

    /// Receives what has come on the connection of a reader into its block, waiting for the
    /// socket when nothing has: `Ok(true)` when a cancel cut the wait short.
    fn net_fill(&mut self, reader: &Rc<RefCell<Reader>>, source: Option<&Rc<RefCell<Cancel>>>, at: Span) -> Res<Result<bool, std::io::Error>> {
        let stream = reader.borrow().net.as_ref().expect("a reader of a connection").stream.clone();
        let fd = crate::net::fd_of(&*stream);
        let mut bytes = vec![0u8; STREAM_BUFFER];
        loop {
            match (&*stream).read(&mut bytes) {
                Ok(got) => {
                    let mut held = reader.borrow_mut();
                    let net = held.net.as_mut().expect("a reader of a connection");
                    net.ended |= got == 0;
                    net.block.drain(..net.at);
                    net.at = 0;
                    net.block.extend_from_slice(&bytes[..got]);
                    return Ok(Ok(false));
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    if self.wait_for(Outside::Socket(fd, false), source, at)? {
                        return Ok(Ok(true));
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => return Ok(Err(error)),
            }
        }
    }

    /// The next line into `slot`, without its `\n` or `\r\n`: `Ok(true)`, `Ok(false)` at the
    /// end, or `Error`. A line that is not text is used up, and `slot` is left empty.
    fn read_line(&mut self, reader: &Rc<RefCell<Reader>>, slot: &Cell, text: bool, at: Span) -> Res<Value> {
        if reader.borrow().net.is_some() {
            let call = if text { StreamCall::ReadLine } else { StreamCall::ReadLineBytes };
            return self.net_read(call, reader, Some(slot), &Items::default(), None, at);
        }
        let mut bytes = Vec::new();
        let read = self.reading(reader, |source| source.read_until(b'\n', &mut bytes))?;
        let start = reader.borrow().done;
        reader.borrow_mut().done += bytes.len() as u64;
        // The line goes into the text (or the list of bytes) that is there, which keeps its room.
        let put = |line: &str| put_line(slot, line.as_bytes());
        Ok(match read {
            Err(error) => {
                put("");
                failed(io_cause(Some(&error), error.raw_os_error()))
            }
            Ok(0) => {
                put("");
                ok(Value::Bool(false))
            }
            Ok(_) => {
                if bytes.last() == Some(&b'\n') {
                    bytes.pop();
                    if bytes.last() == Some(&b'\r') {
                        bytes.pop();
                    }
                }
                if !text {
                    put_line(slot, &bytes);
                    return Ok(ok(Value::Bool(true)));
                }
                match std::str::from_utf8(&bytes) {
                    Ok(line) => {
                        put(line);
                        ok(Value::Bool(true))
                    }
                    Err(error) => {
                        put("");
                        failed(io_cause(None, None).invalid_text(start + error.valid_up_to() as u64))
                    }
                }
            }
        })
    }

    /// What `reader.lines()` gives next: a line of its own, or the error that ends it.
    fn next_line(&mut self, lines: &Rc<RefCell<Lines>>, at: Span) -> Res<Option<Value>> {
        if lines.borrow().done {
            return Ok(None);
        }
        let reader = lines.borrow().reader.clone();
        self.input_held(&reader, false, at)?;
        let line = cell(Value::Str(Rc::new(String::new())));
        let result = self.read_line(&reader, &line, true, at)?;
        Ok(match result {
            Value::Enum(_, 0, fields) if matches!(*fields[0].borrow(), Value::Bool(true)) => Some(ok(line.borrow().clone())),
            Value::Enum(_, 0, _) => {
                lines.borrow_mut().done = true;
                None
            }
            error => {
                lines.borrow_mut().done = true;
                Some(error)
            }
        })
    }

    /// Writes `bytes` through a writer; `flush`: what its buffer holds goes out too. Gives
    /// `Ok()`, or the first error the writer met.
    /// `write_stream`, but for an async method of a writer into the input of another program
    /// (`away`): the block goes out on a thread of its own while this fiber waits, as compiled
    /// code writes it on a thread of input and output, so the program it writes to, and a task
    /// that reads what that program prints, go on meanwhile (issue 10). The wait is not cut
    /// short by a token, which was looked at before; a task that is cut short gives `Cancelled`,
    /// and the thread writes the block to its end.
    fn write_out(&mut self, writer: &Rc<RefCell<Writer>>, bytes: &[u8], flush: bool, away: bool, at: Span) -> Res<Value> {
        let piped = away && writer.borrow().pipe && matches!(writer.borrow().sink, Sink::File(Some(_)));
        if !piped {
            return self.write_stream(writer, bytes, flush);
        }
        let taken = {
            let mut held = writer.borrow_mut();
            let held = &mut *held;
            if let Some(cause) = &held.failed {
                return Ok(failed(cause.clone()));
            }
            held.buffer.extend_from_slice(bytes);
            if !flush && held.buffer.len() < STREAM_BUFFER {
                return Ok(ok(Value::Void));
            }
            let Sink::File(Some(file)) = &held.sink else { unreachable!("just seen") };
            file.try_clone().map(|copy| (copy, std::mem::take(&mut held.buffer)))
        };
        let done = match taken {
            Err(error) => Err(error),
            Ok(_) if self.cut_now() => return Ok(failed(io_cancelled())),
            Ok((mut file, block)) => {
                let (id, done) = self.work(at)?;
                let slot = std::sync::Arc::new(Mutex::new(None));
                let kept = slot.clone();
                beside(at, "writing to another program", move || {
                    let written = file.write_all(&block);
                    drop(file);
                    *kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(written);
                    done.tell(id);
                })?;
                self.wait_for(Outside::Work(id), None, at)?;
                let written = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
                match written {
                    Some(written) => written,
                    None => return Ok(failed(io_cancelled())),
                }
            }
        };
        Ok(match done {
            Ok(()) => ok(Value::Void),
            Err(error) => {
                let cause = io_cause(Some(&error), error.raw_os_error());
                writer.borrow_mut().failed = Some(cause.clone());
                failed(cause)
            }
        })
    }

    fn write_stream(&mut self, writer: &Rc<RefCell<Writer>>, bytes: &[u8], flush: bool) -> Res<Value> {
        let mut writer = writer.borrow_mut();
        if let Some(cause) = &writer.failed {
            return Ok(failed(cause.clone()));
        }
        let writer = &mut *writer;
        let result = match &mut writer.sink {
            Sink::Stdout => {
                let mut out = self.io.out.borrow_mut();
                match out.write_all(bytes).and_then(|()| if flush { out.flush() } else { Ok(()) }) {
                    Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => return Err(output_failed(error)),
                    other => other,
                }
            }
            // As `printError`: in a test it is kept for the `FAIL` line.
            Sink::Stderr if self.in_test => {
                self.io.test_err.borrow_mut().push_str(&String::from_utf8_lossy(bytes));
                Ok(())
            }
            // A pipe whose reader is gone ends the program as `printError` does, where there is
            // `SIGPIPE` (2055).
            Sink::Stderr => {
                self.flush_out()?;
                let mut world = self.io.world.borrow_mut();
                match world.err.write_all(bytes).and_then(|()| if flush { world.err.flush() } else { Ok(()) }) {
                    Err(error) if cfg!(unix) && error.kind() == std::io::ErrorKind::BrokenPipe => return Err(output_failed(error)),
                    other => other,
                }
            }
            Sink::File(file) => {
                writer.buffer.extend_from_slice(bytes);
                match flush || writer.buffer.len() >= STREAM_BUFFER {
                    true => {
                        let file = file.as_mut().expect("a closed writer is moved");
                        let result = file.write_all(&writer.buffer);
                        writer.buffer.clear();
                        result
                    }
                    false => Ok(()),
                }
            }
        };
        Ok(match result {
            Ok(()) => ok(Value::Void),
            Err(error) => {
                let cause = io_cause(Some(&error), error.raw_os_error());
                writer.failed = Some(cause.clone());
                failed(cause)
            }
        })
    }

    fn write_line(&mut self, text: &str) -> Res<()> {
        writeln!(self.io.out.borrow_mut(), "{text}").map_err(output_failed)
    }
}

/// Writing where `print` writes failed: the program stops.
fn output_failed(error: std::io::Error) -> Unwind {
    ending();
    match error.kind() {
        std::io::ErrorKind::BrokenPipe => Unwind::Stop(Box::new(Stop::OutputClosed)),
        _ => Unwind::Stop(Box::new(Stop::OutputFailed(error.to_string()))),
    }
}

fn binary(op: BinOp, left: Value, right: Value, span: Span) -> Result<Value, Diag> {
    use std::cmp::Ordering;

    let ordering: Ordering = match (&left, &right) {
        (Value::Int(ty, a), Value::Int(_, b)) if !op.is_comparison() => return arithmetic(op, *ty, *a, *b, span),
        // Two sets of a `flags enum`, whose bits stand where the variant of another enum does.
        (Value::Enum(name, a, none), Value::Enum(_, b, _)) => {
            let bits = match op {
                BinOp::BitAnd => a & b,
                BinOp::BitOr => a | b,
                BinOp::BitXor => a ^ b,
                _ => unreachable!("the checker gives a set of flags these operators only"),
            };
            return Ok(Value::Enum(name.clone(), bits, none.clone()));
        }
        (Value::Int(_, a), Value::Int(_, b)) => a.cmp(b),
        (Value::Float(ty, a), Value::Float(_, b)) if !op.is_comparison() => return Ok(Value::Float(*ty, fractional(op, *ty, *a, *b))),
        // As the hardware compares: nothing is equal to `NaN`, nor before or after it.
        (Value::Float(_, a), Value::Float(_, b)) => match a.partial_cmp(b) {
            Some(ordering) => ordering,
            None => return Ok(Value::Bool(op == BinOp::Ne)),
        },
        (Value::Str(a), Value::Str(b)) => a.cmp(b),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        (Value::Char(a), Value::Char(b)) => a.cmp(b),
        _ => unreachable!("the checker rules out other operand types"),
    };
    Ok(Value::Bool(match op {
        BinOp::Eq => ordering == Ordering::Equal,
        BinOp::Ne => ordering != Ordering::Equal,
        BinOp::Lt => ordering == Ordering::Less,
        BinOp::Le => ordering != Ordering::Greater,
        BinOp::Gt => ordering == Ordering::Greater,
        BinOp::Ge => ordering != Ordering::Less,
        _ => unreachable!("only comparisons reach here"),
    }))
}

/// `+`, `-`, `*`, `/` and `%` as the hardware does them, a `float` in `f32`: no panic, a
/// division by zero gives an infinity or `NaN`. `%` keeps the sign of the left side, as C's
/// `fmod` does.
fn fractional(op: BinOp, ty: FloatTy, a: f64, b: f64) -> f64 {
    match ty {
        FloatTy::Float => {
            let (a, b) = (a as f32, b as f32);
            (match op {
                BinOp::Add => a + b,
                BinOp::Sub => a - b,
                BinOp::Mul => a * b,
                BinOp::Div => a / b,
                BinOp::Rem => a % b,
                _ => unreachable!("only arithmetic reaches here"),
            }) as f64
        }
        FloatTy::Double => match op {
            BinOp::Add => a + b,
            BinOp::Sub => a - b,
            BinOp::Mul => a * b,
            BinOp::Div => a / b,
            BinOp::Rem => a % b,
            _ => unreachable!("only arithmetic reaches here"),
        },
    }
}

/// A number made into another numeric type where nothing can fail: an integer into a
/// wider one, a number into a fractional type (rounded to the nearest), a `double` into
/// a `float`.
fn convert(value: Value, to: &Ty) -> Value {
    match (value, to) {
        (Value::Int(_, value), Ty::Int(to)) => Value::Int(*to, value),
        (Value::Int(_, value), Ty::Float(FloatTy::Float)) => Value::Float(FloatTy::Float, value as f32 as f64),
        (Value::Int(_, value), Ty::Float(FloatTy::Double)) => Value::Float(FloatTy::Double, value as f64),
        (Value::Float(_, value), Ty::Float(FloatTy::Float)) => Value::Float(FloatTy::Float, value as f32 as f64),
        // A `float` that is a signalling `NaN` (kept by hand, see `float_from_bits`) becomes a quiet
        // one, as the machine makes it (choice 2091).
        (Value::Float(FloatTy::Float, value), Ty::Float(FloatTy::Double)) if value.is_nan() => Value::Float(FloatTy::Double, f64::from_bits(value.to_bits() | 1 << 51)),
        (Value::Float(_, value), Ty::Float(FloatTy::Double)) => Value::Float(FloatTy::Double, value),
        _ => unreachable!("the checker only converts numbers"),
    }
}

/// A number that is no character, as the panic shows it: in hex, as the codes of characters
/// are written (`0xD800`), and a negative one as it is.
fn code_shown(value: i128) -> String {
    match value < 0 {
        true => value.to_string(),
        false => format!("0x{value:X}"),
    }
}

/// The way out a shift by a count past the bits names; compiled code writes the same.
fn shift_hint(ty: IntTy) -> String {
    format!("`& {}` on the count keeps it in range; `rotateLeft` and `rotateRight` turn the bits instead", ty.bits() - 1)
}

/// Overflow panics in every build; `wrappingAdd` is written to wrap on purpose. A shift
/// count outside the bits of the type panics the same way; the bits that `<<` pushes out
/// are gone without a word, since that is what a shift is for.
fn arithmetic(op: BinOp, ty: IntTy, a: i128, b: i128, span: Span) -> Result<Value, Diag> {
    if op.is_shift() && !(0..ty.bits() as i128).contains(&b) {
        return Err(Diag::panic(span, format!("shift by {b} is out of range: {} has {} bits", ty.name(), ty.bits())).hint(shift_hint(ty)));
    }
    // A number is kept as its value, so the bits above the type agree on both sides: an
    // unsigned value has zeros there, and `>>` brings down zeros; a signed one carries its
    // sign up, and `>>` brings the sign down.
    let result = match op {
        BinOp::BitAnd => Some(a & b),
        BinOp::BitOr => Some(a | b),
        BinOp::BitXor => Some(a ^ b),
        BinOp::Shl => return Ok(Value::Int(ty, ty.wrap(a << b))),
        BinOp::Shr => Some(a >> b),
        BinOp::Add => Some(a + b),
        BinOp::Sub => Some(a - b),
        // Two `ulong`s can multiply past what `i128` holds; that does not fit the type either.
        BinOp::Mul => a.checked_mul(b),
        BinOp::Div | BinOp::Rem if b == 0 => {
            let diag = Diag::panic(span, format!("division by zero: {a} {} 0", op.symbol()));
            return Err(match op {
                BinOp::Div => diag.hint("`tryDivide` gives `null` instead"),
                _ => diag,
            });
        }
        BinOp::Div => Some(a / b),
        BinOp::Rem => Some(a % b),
        _ => unreachable!("only arithmetic reaches here"),
    };
    match result {
        Some(result) if ty.fits(result) => Ok(Value::Int(ty, result)),
        _ => {
            let diag = Diag::panic(span, format!("overflow: {a} {} {b} does not fit in {}", op.symbol(), ty.name()));
            Err(match op {
                BinOp::Add => diag.hint("`tryAdd` gives `null` instead, and `wrappingAdd` wraps around"),
                BinOp::Sub => diag.hint("`trySubtract` gives `null` instead, and `wrappingSubtract` wraps around"),
                BinOp::Mul => diag.hint("`tryMultiply` gives `null` instead, and `wrappingMultiply` wraps around"),
                BinOp::Div => diag.hint("`tryDivide` gives `null` instead"),
                _ => diag,
            })
        }
    }
}

/// The methods of the collections that neither compare items nor can fail.
fn collection_method(recv: Value, name: &str, mut args: Vec<Value>) -> Value {
    let lent = |found: Option<Cell>| found.map_or(Value::Null, Value::Borrow);
    match (&recv, name) {
        (Value::List(items), "length") => Value::Int(IntTy::Nint, items.len() as i128),
        (Value::List(items), "clear") => {
            items.clear();
            Value::Void
        }
        (Value::List(items), "add") => {
            items.push(args.remove(0));
            Value::Void
        }
        // The items are `ICopyable`: each gets a cell of its own.
        (Value::List(items), "addAll") => {
            items.extend(&cells_of(&args[0]));
            Value::Void
        }
        // An item kept as bytes is lent to read as a copy, as a byte of a text is.
        (Value::List(items), "get") => {
            let Value::Int(_, at) = args[0] else { unreachable!("the checker makes an index an integer") };
            match items.is_bytes() {
                true => usize::try_from(at).ok().and_then(|at| items.get(at)).map_or(Value::Null, |item| Value::Borrow(cell(item))),
                false => lent(usize::try_from(at).ok().and_then(|at| items.cells().get(at).cloned())),
            }
        }
        (Value::List(items), "removeLast") => items.pop().unwrap_or(Value::Null),
        (Value::List(items), "reverse") => {
            items.reverse();
            Value::Void
        }
        (Value::Set(items), "length") => Value::Int(IntTy::Nint, items.borrow().len() as i128),
        (Value::Set(items), "clear") => {
            items.borrow_mut().clear();
            Value::Void
        }
        (Value::Set(items), "add") => {
            let value = args.remove(0);
            Value::Bool(items.borrow_mut().insert(key_of(&value), value).is_none())
        }
        (Value::Set(items), "contains") => Value::Bool(items.borrow().contains_key(&key_of(&args[0]))),
        (Value::Set(items), "remove") => Value::Bool(items.borrow_mut().remove(&key_of(&args[0])).is_some()),
        (Value::Map(entries), "length") => Value::Int(IntTy::Nint, entries.borrow().len() as i128),
        (Value::Map(entries), "clear") => {
            entries.borrow_mut().clear();
            Value::Void
        }
        (Value::Map(entries), "get") => lent(entries.borrow().get(&key_of(&args[0])).map(|(_, value)| value.clone())),
        (Value::Map(entries), "contains") => Value::Bool(entries.borrow().contains_key(&key_of(&args[0]))),
        (Value::Map(entries), "remove") => {
            let removed = entries.borrow_mut().remove(&key_of(&args[0]));
            removed.map_or(Value::Null, |(_, value)| value.borrow().clone())
        }
        (Value::Map(entries), "getOrAdd") => {
            let initial = args.remove(1);
            let key = args.remove(0);
            let mut entries = entries.borrow_mut();
            let under = key_of(&key);
            if !entries.contains_key(&under) {
                entries.insert(under.clone(), (key, cell(initial)));
            }
            Value::Borrow(entries.get(&under).expect("just put there").1.clone())
        }
        _ => unreachable!("the checker only lets known methods through"),
    }
}

/// The integer type of `tryToInt`, `wrappingToUlong`.
fn converted_to(name: &str) -> IntTy {
    let rest = ["tryTo", "wrappingTo", "saturatingTo"].into_iter().find_map(|kind| name.strip_prefix(kind)).expect("a conversion");
    IntTy::from_title(rest).expect("the checker knows the type")
}

/// `int.MaxValue`, `double.NaN`, `float.Pi`: a `float` as the `double` that holds it.
fn constant(ty: &Ty, name: &str) -> Value {
    match ty {
        Ty::Int(ty) => Value::Int(*ty, if name == "MinValue" { ty.min() } else { ty.max() }),
        Ty::Float(FloatTy::Double) => Value::Float(
            FloatTy::Double,
            match name {
                "MinValue" => f64::MIN,
                "MaxValue" => f64::MAX,
                "NaN" => f64::NAN,
                "Infinity" => f64::INFINITY,
                "Pi" => std::f64::consts::PI,
                _ => std::f64::consts::E,
            },
        ),
        Ty::Float(FloatTy::Float) => Value::Float(
            FloatTy::Float,
            f64::from(match name {
                "MinValue" => f32::MIN,
                "MaxValue" => f32::MAX,
                "NaN" => f32::NAN,
                "Infinity" => f32::INFINITY,
                "Pi" => std::f32::consts::PI,
                _ => std::f32::consts::E,
            }),
        ),
        Ty::Token => Value::Token(None),
        _ => unreachable!("the checker gives constants to number types and the token type only"),
    }
}

/// A number written with the letter after `:` in `{x:X2}`: `digits` is the digits it has at
/// least (`x`, `X`, `b`, `D`) or the digits after the point (`F`). A negative integer is
/// written in hex and in binary as the bits of its type hold it, as C# and Rust write it;
/// in decimal with `-` in front of the digits. The same as `sg_written_as` in compiled code.
fn written_as(value: &Value, letter: Letter, digits: usize) -> String {
    match (value, letter) {
        (Value::Float(ty, value), Letter::Fixed) => match value.is_finite() {
            true => format!("{value:.digits$}"),
            false => show_float(*value, *ty),
        },
        (Value::Float(ty, value), _) if !value.is_finite() => show_float(*value, *ty),
        (Value::Float(_, value), Letter::Exponent | Letter::ExponentUpper) => c_exponent(*value, digits, letter == Letter::ExponentUpper),
        (Value::Float(_, value), Letter::General | Letter::GeneralUpper) => c_general(*value, digits, letter == Letter::GeneralUpper),
        (Value::Int(_, value), Letter::Decimal) => {
            let sign = if *value < 0 { "-" } else { "" };
            format!("{sign}{:0digits$}", value.unsigned_abs())
        }
        (Value::Int(ty, value), _) => {
            let bits = (*value as u128) & (u128::MAX >> (128 - ty.bits()));
            match letter {
                Letter::Hex => format!("{bits:0digits$x}"),
                Letter::HexUpper => format!("{bits:0digits$X}"),
                _ => format!("{bits:0digits$b}"),
            }
        }
        _ => unreachable!("the checker lets a letter through only for a number it fits"),
    }
}

/// A finite number as C's `%.*e` writes it: one digit, the point (none for 0 digits), the
/// digits, `e`, the sign and at least two digits of the exponent. Rust's `{:e}` rounds the
/// exact value to the digits, half to even, as C does; only its exponent is written otherwise.
fn c_exponent(value: f64, digits: usize, upper: bool) -> String {
    let (mantissa, exponent) = exponent_parts(value, digits);
    let sign = if value.is_sign_negative() { "-" } else { "" };
    let e = if upper { 'E' } else { 'e' };
    let exp_sign = if exponent < 0 { '-' } else { '+' };
    format!("{sign}{mantissa}{e}{exp_sign}{:02}", exponent.unsigned_abs())
}

/// The digits of `|value|` rounded to `digits` after the point, and its power of ten.
fn exponent_parts(value: f64, digits: usize) -> (String, i32) {
    let written = format!("{:.digits$e}", value.abs());
    let (mantissa, exponent) = written.split_once('e').expect("`{:e}` writes an `e`");
    (mantissa.to_string(), exponent.parse().expect("`{:e}` writes a number after the `e`"))
}

/// A finite number as C's `%.*g` writes it: `precision` significant digits (0 is 1); the form
/// of `%e` when its exponent is below -4 or not below the precision, else the form of `%f`;
/// zeros at the end of the fraction left out, and the point with them.
fn c_general(value: f64, precision: usize, upper: bool) -> String {
    let precision = precision.max(1);
    let exponent = if value == 0.0 { 0 } else { exponent_parts(value, precision - 1).1 };
    let sign = if value.is_sign_negative() { "-" } else { "" };
    let trim = |text: &str| -> String {
        match text.contains('.') {
            true => text.trim_end_matches('0').trim_end_matches('.').to_string(),
            false => text.to_string(),
        }
    };
    if exponent < -4 || exponent >= precision as i32 {
        let (mantissa, exponent) = exponent_parts(value, precision - 1);
        let e = if upper { 'E' } else { 'e' };
        let exp_sign = if exponent < 0 { '-' } else { '+' };
        format!("{sign}{}{e}{exp_sign}{:02}", trim(&mantissa), exponent.unsigned_abs())
    } else {
        let after = (precision as i32 - 1 - exponent) as usize;
        format!("{sign}{}", trim(&format!("{:.after$}", value.abs())))
    }
}

/// The number a text writes, in the type: `Err(Some(position))` where the text stops being
/// a number (its length when it ends too early), `Err(None)` when an integer type does not
/// hold it. A fractional number past the type is `Infinity`.
/// `radix` is 10, or 16 for `parseHex` (an integer only). The same rules as
/// `sg_read_whole` and `sg_read_fraction` in compiled code.
fn parse_number(text: &[u8], ty: &Ty, radix: u32) -> Result<Value, Option<usize>> {
    let signed = matches!(text.first(), Some(b'-' | b'+'));
    let start = usize::from(signed);
    let digits_from = |at: usize| text[at..].iter().take_while(|byte| byte.is_ascii_digit()).count();
    match ty {
        Ty::Int(ty) => {
            if text.first() == Some(&b'-') && !ty.signed() {
                return Err(Some(0));
            }
            let digits = text[start..].iter().take_while(|byte| char::from(**byte).is_digit(radix)).count();
            if digits == 0 || start + digits < text.len() {
                return Err(Some(start + digits));
            }
            // Every digit is looked at first: a text that is not a number says so even
            // when it is long.
            let mut value: i128 = 0;
            for byte in &text[start..] {
                value = value * i128::from(radix) + i128::from(char::from(*byte).to_digit(radix).expect("checked to be a digit"));
                if value > 1 << 64 {
                    return Err(None);
                }
            }
            let value = if text[0] == b'-' { -value } else { value };
            if ty.fits(value) { Ok(Value::Int(*ty, value)) } else { Err(None) }
        }
        Ty::Float(ty) => {
            // What `print` writes, it reads back: `NaN`, `Infinity`, `-Infinity`.
            let rest = &text[start..];
            if rest == b"NaN" && !signed {
                return Ok(Value::Float(*ty, f64::NAN));
            }
            if rest == b"Infinity" {
                return Ok(Value::Float(*ty, if text[0] == b'-' { f64::NEG_INFINITY } else { f64::INFINITY }));
            }
            let mut at = start + digits_from(start);
            let mut digits = at - start;
            if text.get(at) == Some(&b'.') {
                let after = digits_from(at + 1);
                (at, digits) = (at + 1 + after, digits + after);
            }
            if digits == 0 {
                return Err(Some(at));
            }
            if matches!(text.get(at), Some(b'e' | b'E')) {
                at += 1;
                if matches!(text.get(at), Some(b'-' | b'+')) {
                    at += 1;
                }
                let exponent = digits_from(at);
                at += exponent;
                if exponent == 0 {
                    return Err(Some(at));
                }
            }
            if at < text.len() {
                return Err(Some(at));
            }
            let written = std::str::from_utf8(text).expect("only ASCII is left");
            let value = match ty {
                FloatTy::Float => f64::from(written.parse::<f32>().expect("checked above")),
                FloatTy::Double => written.parse::<f64>().expect("checked above"),
            };
            // Past the largest number it is `Infinity`, as in Rust, C# and C.
            Ok(Value::Float(*ty, value))
        }
        _ => unreachable!("the checker gives `parse` to number types only"),
    }
}

/// `pow`, `atan2`, `min`, `max`; on a `float` in `f32`. `min` and `max` give `NaN` if either
/// side is one, and take `-0` as less than `0`, as C# does.
fn float_method2(ty: FloatTy, a: f64, name: &str, b: f64) -> Value {
    let pick = |a: f64, b: f64| -> f64 {
        if a.is_nan() || b.is_nan() {
            return f64::NAN;
        }
        let a_first = match a == b {
            true => (name == "min") == a.is_sign_negative(),
            false => (name == "min") == (a < b),
        };
        if a_first { a } else { b }
    };
    let (single, other) = (a as f32, b as f32);
    // SAFETY: functions of C's math library, which take and give numbers.
    let result = unsafe {
        match (ty, name) {
            (_, "min" | "max") => pick(a, b),
            (FloatTy::Float, "pow") => f64::from(single.powf(other)),
            (FloatTy::Float, "hypot") => f64::from(libm::hypotf(single, other)),
            (FloatTy::Float, "copySign") => f64::from(single.copysign(other)),
            (FloatTy::Float, "ieeeRemainder") => f64::from(libm::remainderf(single, other)),
            (FloatTy::Float, _) => f64::from(single.atan2(other)),
            (FloatTy::Double, "pow") => a.powf(b),
            (FloatTy::Double, "hypot") => libm::hypot(a, b),
            (FloatTy::Double, "copySign") => a.copysign(b),
            (FloatTy::Double, "ieeeRemainder") => libm::remainder(a, b),
            (FloatTy::Double, _) => a.atan2(b),
        }
    };
    Value::Float(ty, result)
}

/// The power of two of a fractional number, as C's `ilogb` finds it (the number is between 2^e
/// and 2^(e+1)), read from its bits; `None` for 0, `NaN` and the infinities.
fn exponent(ty: FloatTy, value: f64) -> Option<i32> {
    if value == 0.0 || !value.is_finite() {
        return None;
    }
    Some(match ty {
        FloatTy::Float => {
            let bits = (value as f32).to_bits();
            match ((bits >> 23) & 0xff) as i32 {
                0 => -127 - ((bits & 0x7f_ffff).leading_zeros() as i32 - 9),
                stored => stored - 127,
            }
        }
        FloatTy::Double => {
            let bits = value.to_bits();
            match ((bits >> 52) & 0x7ff) as i32 {
                0 => -1023 - ((bits & 0xf_ffff_ffff_ffff).leading_zeros() as i32 - 12),
                stored => stored - 1023,
            }
        }
    })
}

/// The next number of the type above (`up`) or below, as IEEE 754's `nextUp` and `nextDown`:
/// `NaN` stays, and an infinity in the direction stays.
fn next_f64(value: f64, up: bool) -> f64 {
    if !up {
        return -next_f64(-value, true);
    }
    if value.is_nan() || value == f64::INFINITY {
        return value;
    }
    if value == 0.0 {
        return f64::from_bits(1);
    }
    let bits = value.to_bits();
    f64::from_bits(if value > 0.0 { bits + 1 } else { bits - 1 })
}

fn next_f32(value: f32, up: bool) -> f32 {
    if !up {
        return -next_f32(-value, true);
    }
    if value.is_nan() || value == f32::INFINITY {
        return value;
    }
    if value == 0.0 {
        return f32::from_bits(1);
    }
    let bits = value.to_bits();
    f32::from_bits(if value > 0.0 { bits + 1 } else { bits - 1 })
}

/// The functions of C's math library that are not correctly rounded everywhere, called as
/// compiled code calls them, so that both give the same digits on one machine. Rust's own
/// `asinh` and the others are written in Rust and may differ in the last digit.
mod libm {
    use crate::types::FloatTy;

    extern "C" {
        pub fn sinh(x: f64) -> f64;
        pub fn cosh(x: f64) -> f64;
        pub fn tanh(x: f64) -> f64;
        pub fn asinh(x: f64) -> f64;
        pub fn acosh(x: f64) -> f64;
        pub fn atanh(x: f64) -> f64;
        pub fn cbrt(x: f64) -> f64;
        pub fn exp2(x: f64) -> f64;
        pub fn expm1(x: f64) -> f64;
        pub fn log1p(x: f64) -> f64;
        pub fn erf(x: f64) -> f64;
        pub fn erfc(x: f64) -> f64;
        pub fn tgamma(x: f64) -> f64;
        pub fn remainder(x: f64, y: f64) -> f64;
        pub fn scalbn(x: f64, n: i32) -> f64;
        pub fn sinhf(x: f32) -> f32;
        pub fn coshf(x: f32) -> f32;
        pub fn tanhf(x: f32) -> f32;
        pub fn asinhf(x: f32) -> f32;
        pub fn acoshf(x: f32) -> f32;
        pub fn atanhf(x: f32) -> f32;
        pub fn cbrtf(x: f32) -> f32;
        pub fn exp2f(x: f32) -> f32;
        pub fn expm1f(x: f32) -> f32;
        pub fn log1pf(x: f32) -> f32;
        pub fn erff(x: f32) -> f32;
        pub fn erfcf(x: f32) -> f32;
        pub fn tgammaf(x: f32) -> f32;
        pub fn remainderf(x: f32, y: f32) -> f32;
        pub fn scalbnf(x: f32, n: i32) -> f32;
        #[cfg_attr(windows, link_name = "_hypot")]
        pub fn hypot(x: f64, y: f64) -> f64;
        #[cfg_attr(windows, link_name = "_hypotf")]
        pub fn hypotf(x: f32, y: f32) -> f32;
        // `lgamma` writes the sign into a variable that all threads share; `lgamma_r` gives it
        // back instead. Windows has no `lgamma_r`, and its `lgamma` writes no such variable.
        #[cfg(not(windows))]
        fn lgamma_r(x: f64, sign: *mut i32) -> f64;
        #[cfg(not(windows))]
        fn lgammaf_r(x: f32, sign: *mut i32) -> f32;
        #[cfg(windows)]
        fn lgamma(x: f64) -> f64;
        #[cfg(windows)]
        fn lgammaf(x: f32) -> f32;
    }

    #[cfg(not(windows))]
    fn log_gamma(x: f64) -> f64 {
        let mut sign = 0;
        // SAFETY: `sign` is a place the function writes.
        unsafe { lgamma_r(x, &mut sign) }
    }

    #[cfg(not(windows))]
    fn log_gamma_f(x: f32) -> f32 {
        let mut sign = 0;
        // SAFETY: `sign` is a place the function writes.
        unsafe { lgammaf_r(x, &mut sign) }
    }

    #[cfg(windows)]
    fn log_gamma(x: f64) -> f64 {
        // SAFETY: a function of C's math library.
        unsafe { lgamma(x) }
    }

    #[cfg(windows)]
    fn log_gamma_f(x: f32) -> f32 {
        // SAFETY: a function of C's math library.
        unsafe { lgammaf(x) }
    }

    /// `x.sinh()` and the others of `FLOAT_ONE` that C's library finds.
    pub fn one(ty: FloatTy, name: &str, x: f64) -> f64 {
        // SAFETY: functions of C's math library, which take and give numbers.
        unsafe {
            match ty {
                FloatTy::Float => {
                    let x = x as f32;
                    f64::from(match name {
                        "sinh" => sinhf(x),
                        "cosh" => coshf(x),
                        "tanh" => tanhf(x),
                        "asinh" => asinhf(x),
                        "acosh" => acoshf(x),
                        "atanh" => atanhf(x),
                        "cbrt" => cbrtf(x),
                        "exp2" => exp2f(x),
                        "expMinusOne" => expm1f(x),
                        "logOnePlus" => log1pf(x),
                        "erf" => erff(x),
                        "erfc" => erfcf(x),
                        "gamma" => tgammaf(x),
                        _ => log_gamma_f(x),
                    })
                }
                FloatTy::Double => match name {
                    "sinh" => sinh(x),
                    "cosh" => cosh(x),
                    "tanh" => tanh(x),
                    "asinh" => asinh(x),
                    "acosh" => acosh(x),
                    "atanh" => atanh(x),
                    "cbrt" => cbrt(x),
                    "exp2" => exp2(x),
                    "expMinusOne" => expm1(x),
                    "logOnePlus" => log1p(x),
                    "erf" => erf(x),
                    "erfc" => erfc(x),
                    "gamma" => tgamma(x),
                    _ => log_gamma(x),
                },
            }
        }
    }
}

/// A `float` is held as an `f64` here. A `NaN` is widened and narrowed by hand, its payload
/// moved over as it is, so that `float.fromBits(b).toBits()` is `b` for every `b`, as the
/// compiled program has it: the machine's conversion would make a signaling `NaN` quiet.
fn float_from_bits(bits: u32) -> f64 {
    let value = f32::from_bits(bits);
    if !value.is_nan() {
        return f64::from(value);
    }
    let bits = u64::from(bits);
    f64::from_bits(((bits & 0x8000_0000) << 32) | 0x7ff0_0000_0000_0000 | ((bits & 0x007f_ffff) << 29))
}

/// The bits of a `float` held as an `f64`; the other way of `float_from_bits`.
fn float_to_bits(value: f64) -> u32 {
    if !value.is_nan() {
        return (value as f32).to_bits();
    }
    let bits = value.to_bits();
    let payload = ((bits >> 29) & 0x007f_ffff) as u32;
    // A payload only in the low bits, which no `float` has, stays a `NaN`: quiet.
    let payload = if payload == 0 { 0x0040_0000 } else { payload };
    ((bits >> 32) & 0x8000_0000) as u32 | 0x7f80_0000 | payload
}

/// `abs`, `sqrt`, `floor`, `ceil`, `round` (half away from zero), `truncate`, `isNaN`,
/// `isInfinite`, and the functions of the C library: `exp`, `log`, `sin` and the rest. On a
/// `float` in `f32`.
fn float_method(ty: FloatTy, value: f64, name: &str) -> Value {
    match name {
        "isNaN" => return Value::Bool(value.is_nan()),
        "isInfinite" => return Value::Bool(value.is_infinite()),
        "isFinite" => return Value::Bool(value.is_finite()),
        "isSignNegative" => return Value::Bool(value.is_sign_negative()),
        "toBits" => {
            return match ty {
                FloatTy::Float => Value::Int(IntTy::Uint, i128::from(float_to_bits(value))),
                FloatTy::Double => Value::Int(IntTy::Ulong, i128::from(value.to_bits())),
            }
        }
        "exponent" => return exponent(ty, value).map_or(Value::Null, |power| Value::Int(IntTy::Int, i128::from(power))),
        "nextUp" | "nextDown" => {
            let up = name == "nextUp";
            return Value::Float(
                ty,
                match ty {
                    FloatTy::Float => f64::from(next_f32(value as f32, up)),
                    FloatTy::Double => next_f64(value, up),
                },
            );
        }
        // What is left after `truncate`, with the sign of `x`, as C's `modf` gives it.
        "fraction" if value.is_infinite() => return Value::Float(ty, 0.0f64.copysign(value)),
        "fraction" => return Value::Float(ty, (value - value.trunc()).copysign(value)),
        "roundToEven" => return Value::Float(ty, value.round_ties_even()),
        _ if crate::check::FLOAT_ONE.contains(&name) => return Value::Float(ty, libm::one(ty, name, value)),
        _ => {}
    }
    let result = match ty {
        FloatTy::Float => {
            let value = value as f32;
            (match name {
                "abs" => value.abs(),
                "sqrt" => value.sqrt(),
                "floor" => value.floor(),
                "ceil" => value.ceil(),
                "round" => value.round(),
                "exp" => value.exp(),
                "log" => value.ln(),
                "log2" => value.log2(),
                "log10" => value.log10(),
                "sin" => value.sin(),
                "cos" => value.cos(),
                "tan" => value.tan(),
                "asin" => value.asin(),
                "acos" => value.acos(),
                "atan" => value.atan(),
                _ => value.trunc(),
            }) as f64
        }
        FloatTy::Double => match name {
            "abs" => value.abs(),
            "sqrt" => value.sqrt(),
            "floor" => value.floor(),
            "ceil" => value.ceil(),
            "round" => value.round(),
            "exp" => value.exp(),
            "log" => value.ln(),
            "log2" => value.log2(),
            "log10" => value.log10(),
            "sin" => value.sin(),
            "cos" => value.cos(),
            "tan" => value.tan(),
            "asin" => value.asin(),
            "acos" => value.acos(),
            "atan" => value.atan(),
            _ => value.trunc(),
        },
    };
    Value::Float(ty, result)
}

/// A character inside another value, or in an `assert` message: in single quotes, with the
/// escapes a character constant has, and one that is not seen or drives the terminal by its
/// code (`plain::hides`, choice 2650). Compiled code writes it the same way.
pub fn quoted_char(value: char) -> String {
    match value {
        '\'' => "'\\''".to_string(),
        '\\' => "'\\\\'".to_string(),
        '\n' => "'\\n'".to_string(),
        '\t' => "'\\t'".to_string(),
        '\r' => "'\\r'".to_string(),
        '\0' => "'\\0'".to_string(),
        _ if crate::plain::hides(value) => format!("'\\u{{{:x}}}'", value as u32),
        _ => format!("'{value}'"),
    }
}

/// An ASCII method of a `char` or a `byte` on the code: a test gives `Ok`, a change of case
/// gives `Err` with the new code.
fn ascii_method(code: u32, name: &str) -> Result<bool, u32> {
    let Ok(byte) = u8::try_from(code) else {
        return if name.starts_with("is") { Ok(false) } else { Err(code) };
    };
    match name {
        "isAscii" => Ok(byte.is_ascii()),
        "isAsciiDigit" => Ok(byte.is_ascii_digit()),
        "isAsciiLetter" => Ok(byte.is_ascii_alphabetic()),
        "isAsciiAlphanumeric" => Ok(byte.is_ascii_alphanumeric()),
        "isAsciiUpper" => Ok(byte.is_ascii_uppercase()),
        "isAsciiLower" => Ok(byte.is_ascii_lowercase()),
        "isAsciiWhitespace" => Ok(byte.is_ascii_whitespace()),
        "toAsciiUpper" => Err(byte.to_ascii_uppercase() as u32),
        _ => Err(byte.to_ascii_lowercase() as u32),
    }
}

/// What C23's `<stdbit.h>` finds in the bits of an integer, read without its sign; `count` is
/// the count of a rotation, cut to the width of the type as it is in compiled code.
fn int_bits(ty: IntTy, value: i128, name: &str, count: i128) -> Result<Value, String> {
    let width = ty.bits();
    let mask = u128::MAX >> (128 - width);
    let bits = value as u128 & mask;
    let count_of = |n: u32| Value::Int(IntTy::Int, n as i128);
    let leading = |bits: u128| bits.leading_zeros() - (128 - width);
    let back = |bits: u128| Value::Int(ty, ty.wrap(bits as i128));
    Ok(match name {
        "countOnes" => count_of(bits.count_ones()),
        "countZeros" => count_of(width - bits.count_ones()),
        "leadingZeros" => count_of(leading(bits)),
        "trailingZeros" => count_of(bits.trailing_zeros().min(width)),
        "leadingOnes" => count_of(leading(!bits & mask)),
        "trailingOnes" => count_of((!bits).trailing_zeros()),
        "rotateLeft" | "rotateRight" => {
            let k = (count & (width as i128 - 1)) as u32;
            let k = if name == "rotateLeft" { k } else { (width - k) % width };
            back(((bits << k) | (bits >> ((width - k) % width))) & mask)
        }
        "reverseBytes" => back(u128::from_be_bytes(bits.to_le_bytes()) >> (128 - width)),
        "reverseBits" => back(bits.reverse_bits() >> (128 - width)),
        "isPowerOfTwo" => Value::Bool(bits.is_power_of_two()),
        "log2" if bits == 0 => return Err("log2 of 0: no power of two is 0".to_string()),
        "log2" => count_of(127 - bits.leading_zeros()),
        _ => match bits.max(1).next_power_of_two() {
            next if next <= mask => back(next),
            _ => return Err(format!("overflow: the next power of two of {value} does not fit in {}", ty.name())),
        },
    })
}

fn method(recv: Value, name: &str, args: Vec<Value>) -> Value {
    match (&recv, name, args.as_slice()) {
        // `null` where the plain operator would panic.
        (Value::Int(ty, a), "tryAdd" | "trySubtract" | "tryMultiply" | "tryDivide", [Value::Int(_, b)]) => {
            let (a, b) = (*a, *b);
            let result = match name {
                "tryAdd" => Some(a + b),
                "trySubtract" => Some(a - b),
                "tryMultiply" => a.checked_mul(b),
                _ if b == 0 => return Value::Null,
                _ => Some(a / b),
            };
            match result {
                Some(result) if ty.fits(result) => Value::Int(*ty, result),
                _ => Value::Null,
            }
        }
        // The bytes of the number in an array, the lowest first, or the highest first.
        (Value::Int(ty, value), "toLittleEndian" | "toBigEndian", []) => {
            let bits = *value as u128;
            let mut bytes: Vec<u8> = (0..ty.bits() / 8).map(|at| ((bits >> (at * 8)) & 0xff) as u8).collect();
            if name == "toBigEndian" {
                bytes.reverse();
            }
            Value::Array(Items::of_bytes(Kind::Int(IntTy::Byte), bytes))
        }
        (Value::Int(_, value), "tryToChar", []) => crate::check::char_of(*value).map_or(Value::Null, Value::Char),
        (Value::Int(_, value), _, []) if crate::check::is_conversion(name) => {
            let to = converted_to(name);
            match name {
                _ if name.starts_with("saturatingTo") => Value::Int(to, (*value).clamp(to.min(), to.max())),
                _ if name.starts_with("wrappingTo") => Value::Int(to, to.wrap(*value)),
                _ if to.fits(*value) => Value::Int(to, *value),
                _ => Value::Null,
            }
        }
        // Toward zero, as a cast; `NaN` and what lies past the type give `null`, or the
        // nearest end of it (0 for `NaN`).
        (Value::Float(_, value), _, []) if crate::check::is_conversion(name) => {
            let to = converted_to(name);
            match float_fits(*value, to) {
                true => Value::Int(to, value.trunc() as i128),
                false if name.starts_with("tryTo") => Value::Null,
                false if value.is_nan() => Value::Int(to, 0),
                false => Value::Int(to, if *value < 0.0 { to.min() } else { to.max() }),
            }
        }
        // `-x` and the absolute value, that give `null` or wrap where `-x` would overflow.
        (Value::Int(ty, value), "tryAbs" | "tryNegate", []) => {
            let result = if name == "tryAbs" { value.abs() } else { -value };
            if ty.fits(result) { Value::Int(*ty, result) } else { Value::Null }
        }
        (Value::Int(ty, value), "wrappingAbs", []) => Value::Int(*ty, ty.wrap(value.abs())),
        (Value::Int(ty, value), "wrappingNegate", []) => Value::Int(*ty, ty.wrap(-value)),
        (Value::Int(ty, value), "unsignedAbs", []) => Value::Int(ty.unsigned(), value.abs()),
        // The nearest end of the type where the plain operator would overflow.
        (Value::Int(ty, a), "saturatingAdd" | "saturatingSubtract" | "saturatingMultiply", [Value::Int(_, b)]) => {
            let result = match name {
                "saturatingAdd" => a.saturating_add(*b),
                "saturatingSubtract" => a.saturating_sub(*b),
                _ => a.saturating_mul(*b),
            };
            Value::Int(*ty, result.clamp(ty.min(), ty.max()))
        }
        (Value::Float(ty, value), "scaleByPowerOfTwo", [Value::Int(_, power)]) => {
            let power = (*power).clamp(i32::MIN as i128, i32::MAX as i128) as i32;
            // SAFETY: functions of C's math library, which take and give numbers.
            Value::Float(*ty, unsafe {
                match ty {
                    FloatTy::Float => f64::from(libm::scalbnf(*value as f32, power)),
                    FloatTy::Double => libm::scalbn(*value, power),
                }
            })
        }
        (Value::Int(ty, a), "min" | "max", [Value::Int(_, b)]) => Value::Int(*ty, if name == "min" { *a.min(b) } else { *a.max(b) }),
        (Value::Float(ty, a), "pow" | "atan2" | "min" | "max" | "hypot" | "copySign" | "ieeeRemainder", [Value::Float(_, b)]) => float_method2(*ty, *a, name, *b),
        (Value::Float(ty, a), "fusedMultiplyAdd", [Value::Float(_, b), Value::Float(_, c)]) => Value::Float(
            *ty,
            match ty {
                FloatTy::Float => (*a as f32).mul_add(*b as f32, *c as f32) as f64,
                FloatTy::Double => a.mul_add(*b, *c),
            },
        ),
        (Value::Char(value), _, []) if name.starts_with("isAscii") || name.starts_with("toAscii") => match ascii_method(*value as u32, name) {
            Ok(test) => Value::Bool(test),
            Err(changed) => Value::Char(char::from_u32(changed).expect("an ASCII change keeps a character")),
        },
        (Value::Int(ty, value), _, []) if name.starts_with("isAscii") || name.starts_with("toAscii") => match ascii_method(*value as u32, name) {
            Ok(test) => Value::Bool(test),
            Err(changed) => Value::Int(*ty, changed as i128),
        },
        (Value::Char(value), "isWhitespace", []) => Value::Bool(value.is_whitespace()),
        (Value::Char(value), "isLetter" | "isNumeric" | "isAlphanumeric" | "isUpper" | "isLower" | "isControl", []) => {
            use crate::unicode::{CONTROL, LETTER, LOWER, NUMERIC, UPPER};
            let bits = match name {
                "isLetter" => LETTER,
                "isNumeric" => NUMERIC,
                "isAlphanumeric" => LETTER | NUMERIC,
                "isUpper" => UPPER,
                "isLower" => LOWER,
                _ => CONTROL,
            };
            Value::Bool(crate::unicode::is(*value, bits))
        }
        (Value::Char(value), "toUpper", []) => Value::Char(crate::unicode::upper(*value)),
        (Value::Char(value), "toLower", []) => Value::Char(crate::unicode::lower(*value)),
        (Value::Char(value), "foldCase", []) => Value::Char(crate::unicode::simple_fold(*value)),
        (Value::Char(value), "utf8Length", []) => Value::Int(IntTy::Nint, value.len_utf8() as i128),
        (Value::Str(_), "clone", []) => recv,
        (Value::Str(text), "asBytes", []) => Value::Bytes(text.clone(), 0, text.len()),
        (_, "equals", [other]) => Value::Bool(key_of(&recv) == key_of(other)),
        (_, "compare", [other]) => Value::Int(IntTy::Int, key_of(&recv).cmp(&key_of(other)) as i128),
        (Value::Int(ty, a), _, [Value::Int(_, b)]) => {
            let (a, b) = (*a, *b);
            let result = match name {
                "wrappingAdd" => a.wrapping_add(b),
                "wrappingSubtract" => a.wrapping_sub(b),
                _ => a.wrapping_mul(b),
            };
            Value::Int(*ty, ty.wrap(result))
        }
        (_, "toString", []) => Value::Str(recv.format().into()),
        (Value::Float(ty, value), _, []) => float_method(*ty, *value, name),
        (Value::Str(text), "length", []) => Value::Int(IntTy::Nint, text.len() as i128),
        (Value::Str(text), "indexOf" | "lastIndexOf", [part]) => match find_bytes(text.as_bytes(), &needle(part), name == "lastIndexOf") {
            Some(at) => Value::Int(IntTy::Nint, at as i128),
            None => Value::Null,
        },
        (Value::Str(text), "contains", [part]) => Value::Bool(find_bytes(text.as_bytes(), &needle(part), false).is_some()),
        (Value::Str(text), "startsWith", [part]) => Value::Bool(text.as_bytes().starts_with(&needle(part))),
        (Value::Str(text), "endsWith", [part]) => Value::Bool(text.as_bytes().ends_with(&needle(part))),
        (Value::Str(text), "trim", []) => Value::Str(text.trim().to_string().into()),
        (Value::Str(text), "trimStart", []) => Value::Str(text.trim_start().to_string().into()),
        (Value::Str(text), "trimEnd", []) => Value::Str(text.trim_end().to_string().into()),
        (Value::Str(text), "replaceAll", [old, new]) => {
            let (old, new) = (String::from_utf8(needle(old)), String::from_utf8(needle(new)));
            Value::Str(text.replace(&old.expect("a character or a text"), &new.expect("a character or a text")).into())
        }
        (Value::Str(text), "equalsIgnoreAsciiCase", [Value::Str(other)]) => Value::Bool(text.eq_ignore_ascii_case(other)),
        (Value::Str(text), "equalsIgnoreCase", [Value::Str(other)]) => Value::Bool(crate::unicode::equals_ignore_case(text, other)),
        (Value::Str(text), "toUpper", []) => Value::Str(crate::unicode::upper_text(text).into()),
        (Value::Str(text), "toLower", []) => Value::Str(crate::unicode::lower_text(text).into()),
        (Value::Str(text), "foldCase", []) => Value::Str(crate::unicode::fold_text(text).into()),
        (Value::Str(text), "chars" | "split" | "splitWhitespace" | "lines", _) => {
            let kind = match name {
                "chars" => TextIter::Chars,
                "split" => TextIter::Split,
                "splitWhitespace" => TextIter::SplitWhitespace,
                _ => TextIter::Lines,
            };
            let separator = args.first().map_or(Vec::new(), needle);
            let separator = String::from_utf8(separator).expect("a separator is a character or a text");
            Value::Iter(Rc::new(RefCell::new(Cursor { kind, text: text.clone(), at: 0, separator: separator.into(), done: false })))
        }
        (Value::Iter(cursor), "next", []) => cursor.borrow_mut().next().unwrap_or(Value::Null),
        _ => unreachable!("the checker only lets known methods through"),
    }
}

/// The panic of a task that waits in `lock ... when` for what no other task could change: it
/// is the only owner of the values it locks. Compiled code says the same.
pub(crate) fn lonely_wait<'i>(cond: &str, items: &'i [LockItem], text: impl Fn(&'i LockItem) -> &'i str) -> String {
    let names: Vec<String> = items.iter().map(|item| format!("`{}`", text(item))).collect();
    format!("this task waits until `{cond}`, and no other task could make it hold: it is the only owner of {}", names.join(" and "))
}

/// The hint of `lonely_wait`: the task that gives says, inside the value, that it is done. Only
/// a struct has a field to say it in (`held`: the type of what is locked, as written in it).
pub(crate) fn lonely_hint(value: &str, name: &str, held: &Ty) -> String {
    let held = match held.strip_borrow() {
        Ty::Shared(inner, _) => match &**inner {
            Ty::Locked(inner) => &**inner,
            other => other,
        },
        other => other,
    };
    match held {
        Ty::Struct(_) => format!("a task with no more to give says so inside the value before it lets it go, in a field such as `done`: `lock {value} as {name} {{ {name}.done = true }}`, and the condition looks at it: `when ... || {name}.done`"),
        _ => format!("a task with no more to give says so inside the value before it lets it go: make the locked value a struct with the `{held}` and a `bool done`, set `done` in a `lock` block, and look at it in the condition"),
    }
}

#[cfg(test)]
mod let_go_tests {
    use super::*;

    /// A value a million levels deep, of each kind `let_go` takes apart, is let go on a stack of
    /// 256 KB, which the recursion of Rust's drop would overflow (choice 1820).
    #[test]
    fn a_deep_value_is_let_go_without_a_deep_stack() {
        let built = std::thread::Builder::new()
            .stack_size(256 << 10)
            .spawn(|| {
                const DEEP: usize = 1_000_000;
                let mut chain = Value::Null;
                for _ in 0..DEEP {
                    chain = Value::Ptr(cell(chain));
                }
                let_go(chain);
                let mut tree = Value::Null;
                for level in 0..DEEP {
                    tree = match level % 5 {
                        0 => Value::Enum("Tree".into(), 1, Rc::new(vec![cell(Value::Int(IntTy::Int, 1)), cell(tree)])),
                        1 => Value::List(Items::of(vec![cell(tree)])),
                        2 => Value::Array(Items::of(vec![cell(tree)])),
                        3 => Value::Struct("Node".into(), Fields::plain(vec![cell(tree), cell(Value::Bool(true))])),
                        _ => Value::Shared(Held::new(tree, false, Span { start: 0, end: 0 })),
                    };
                }
                let_go(tree);
                LIVE.with(|live| live.borrow().held.len())
            })
            .unwrap()
            .join();
        // Each `shared` value left `LIVE` as it was let go.
        assert_eq!(built.ok(), Some(0));
    }

    /// A value two hundred thousand levels deep that a `match` takes, its arm ending as usual
    /// and by `return`, is let go on a stack of 8 MB, which the recursion of Rust's drop would
    /// overflow (choice 2686).
    #[test]
    fn a_deep_value_a_match_took_is_let_go_without_a_deep_stack() {
        const PROGRAM: &str = "union Tree {\n    Leaf\n    Node(List<Tree> children)\n}\n\n\
            Tree deep(nint levels) {\n    var t = Tree.Leaf\n    for _ in 0..levels {\n        var children = List<Tree>()\n        children.add(t)\n        t = Tree.Node(children)\n    }\n    return t\n}\n\n\
            nint returned(Tree t) {\n    match t {\n        Leaf => return 0\n        Node(children) => return children.length()\n    }\n}\n\n\
            void main() {\n    var n = match deep(200000) {\n        Leaf => (nint)0\n        Node(children) => children.length()\n    }\n    print(n + returned(deep(200000)))\n}\n";
        let printed = std::thread::Builder::new()
            .stack_size(8 << 20)
            .spawn(|| {
                let sources = crate::source::Sources::single(PROGRAM, "");
                let prog = crate::check_all(&sources, false).expect("the program is checked");
                let mut out = Vec::new();
                let mut err = std::io::sink();
                let world = World { args: Vec::new(), input: Box::new(std::io::empty()), input_is_terminal: false, input_waits: false, err_colour: false, output_is_terminal: false, err_is_terminal: false, err: &mut err };
                run_program(&prog, &sources, &mut out, world).expect("the program runs");
                String::from_utf8(out).unwrap()
            })
            .unwrap()
            .join();
        assert_eq!(printed.ok().as_deref(), Some("2\n"));
    }

    #[test]
    fn a_deep_key_is_made_compared_and_let_go_without_a_deep_stack() {
        let done = std::thread::Builder::new()
            .stack_size(256 << 10)
            .spawn(|| {
                const DEEP: usize = 1_000_000;
                let chain = |last: i128| {
                    let mut value = Value::Enum("Link".into(), 0, Rc::new(vec![cell(Value::Int(IntTy::Int, last))]));
                    for _ in 0..DEEP {
                        value = Value::Struct("Node".into(), Fields::plain(vec![cell(Value::Int(IntTy::Int, 1)), cell(Value::Ptr(cell(value)))]));
                    }
                    value
                };
                let (a, b, c) = (chain(0), chain(0), chain(1));
                let (ka, kb, kc) = (key_of(&a), key_of(&b), key_of(&c));
                let same = ka == kb && ka < kc;
                let mut set: Table<Value> = Table::new();
                set.insert(ka, a);
                let found = set.contains_key(&kb) && !set.contains_key(&kc);
                let_go(Value::Set(Rc::new(RefCell::new(set))));
                let mut map: Entries = Table::new();
                map.insert(kb, (b, cell(c)));
                let_go(Value::Map(Rc::new(RefCell::new(map))));
                drop(kc);
                same && found
            })
            .unwrap()
            .join();
        assert_eq!(done.ok(), Some(true));
    }

    #[test]
    fn a_key_of_parts_is_in_the_order_of_its_tree() {
        // `Begin`/`End` keep the order a tree of parts had: a part that is a struct is above one
        // that is not, a shorter list of parts below a longer one that starts the same.
        let int = |n: i128| Value::Int(IntTy::Int, n);
        let node = |parts: Vec<Value>| Value::Struct("S".into(), Fields::plain(parts.into_iter().map(cell).collect()));
        let ordered = [
            node(vec![int(1), node(vec![])]),
            node(vec![int(1), node(vec![int(0)])]),
            node(vec![int(1), node(vec![int(0), int(0)])]),
            node(vec![int(1), node(vec![int(1)])]),
            node(vec![int(1), node(vec![int(1)]), int(0)]),
            node(vec![int(2)]),
        ];
        for pair in ordered.windows(2) {
            assert!(key_of(&pair[0]) < key_of(&pair[1]), "{:?} < {:?}", key_of(&pair[0]), key_of(&pair[1]));
        }
        let text = |t: &str| Value::Str(Rc::new(t.to_string()));
        assert!(key_of(&node(vec![text("z")])) < key_of(&node(vec![node(vec![])])));
        assert_eq!(key_of(&node(vec![int(1), node(vec![int(2)])])), key_of(&node(vec![int(1), node(vec![int(2)])])));
    }
}
