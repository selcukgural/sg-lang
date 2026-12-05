---
name: yield
kind: keyword
summary: Gives a value to a round of the `for` that goes over an iterator function.
see: for, return, break, read, ref
learn: ../docs/learn/book/04-functions.md#declaring-and-returning
---

## Forms

| Form | What it is |
|---|---|
| `yield long multiples(read List<long> xs) { ... }` | an iterator function: each round of a `for` over it gets a `long` |
| `yield x` | in its body: a round of that `for` runs with `x`, and the function goes on after it |
| `yield read string words(read List<string> xs)` | each item is lent to look at |
| `yield ref long each(ref List<long> xs)` | each item is lent to change, for its round |
| `yield T twice<T>(read List<T> xs)` | written once for any type |
| `yield long values(read this)` | a method |
| `yield read T readItems(read this)` | the method `for x in read t` goes over; `refItems` for `ref t`, `takeItems` for `t` given to the loop |
| `for x in multiples(read xs) { ... }` | the only place it is called |
| `return` | ends the iterator function early |

## What it means

`yield` in front of the type of a function makes it an iterator function: one that gives a run of values, one at
a time, to the `for` that goes over it. The type after `yield` is the type of each value. The function returns
nothing.

An iterator function is called at the head of a `for`, and nowhere else. It is not kept in a variable, given to
another function, or used as a function value. Inside it, `yield x` gives `x` to the loop: the body of the loop
runs one round with it, and then the function goes on with the line after the `yield`. The loop ends when the
function ends, at the end of its body or at a `return` with no value.

Nothing is collected on the way. No list is built, and nothing is put on the heap: the compiler makes a copy of
the iterator function for each `for` that goes over it, with the body of that loop called by its name at every
`yield`, so the loop runs as one written by hand does.

The body of the loop is the body of any `for`. `break`, `continue`, `return` and `try` do what they do in every
loop, a loop around it can be left by its name, and the variables of the function around it are read, written
and moved as usual. When the body leaves the loop, the iterator function ends where it gave the item, as at a
`return`: what it holds is let go there, an `IDisposable` value is disposed of, and the lines after the `yield`
do not run.

What is given is written as a returned value is. `yield T` gives a value the round owns. `yield read T` lends
each item to look at: it comes out of what the function was lent with `read`, as a borrow a function returns
does, and the body may keep it for as long as that lives. `yield ref T` lends each item to change, out of what
the function was lent with `ref`, and only for its round.

What the call is given stays given until the loop ends. A list lent with `read` is not changed or moved in the
body of the loop, and what is lent with `ref` is not touched there at all: the function is in the middle of its
work whenever the body runs.

An iterator function may go over another one and give what it finds, changed or not. One that goes over itself,
as a tree does over its branches, gives each item on as it is, `for x in left.values() { yield x }`: such a loop
costs one call for an item however deep the tree is.

An iterator method with one of three names makes its type one a `for` goes over by itself: `for x in read t` is
`for x in t.readItems()`, `for x in ref t` is `for x in t.refItems()`, and `for x in t`, which hands `t` over, is
`for x in t.takeItems()`. The loop finds the method by its name, and calls it with nothing more than the value.

A function that can fail on the way gives a `Result` for each item, and the body opens it. An iterator function
is not `async`, a `for` over one is not written in an `async` function yet, and `yield` is not written in a
`lock` block.

## Examples

### The values of a list that pass a test

```sg
yield long multiples(read List<long> xs) {
    for x in read xs {
        if x % 3 == 0 {
            yield x
        }
    }
}

void main() {
    var xs = List<long> { 3, 4, 9, 12 }
    long total = 0
    for x in multiples(read xs) {
        if x > 10 {
            break
        }
        total += x
    }
    print(total)
}
```

```text
12
```

`multiples` gives 3, then 9, then 12. The body adds the first two; at 12 it leaves the loop with `break`, and
`multiples` ends there.

### Where the loop is left, the function ends

```sg
struct Trace : IDisposable {
    string name

    void dispose(ref this) {
        print($"{this.name} is let go")
    }
}

yield int upTo(int n) {
    var trace = Trace { name = "upTo" }
    for i in 0..n {
        yield i
    }
    print("upTo reached its end")
}

void main() {
    for i in upTo(5) {
        if i == 2 {
            break
        }
        print(i)
    }
    print("after the loop")
}
```

```text
0
1
upTo is let go
after the loop
```

The `break` at 2 ends `upTo` at its `yield`: `trace` is disposed of there, and the line after the loop of `upTo`
never runs.

### A tree, in order

```sg
struct Node {
    long value
    Node*? left
    Node*? right

    yield long values(read this) {
        var left = read this.left
        if left is not null {
            for v in left.values() {
                yield v
            }
        }
        yield this.value
        var right = read this.right
        if right is not null {
            for v in right.values() {
                yield v
            }
        }
    }
}

Node*? build(long low, long high) {
    if low >= high {
        return null
    }
    long mid = low + (high - low) / 2
    return new Node { value = mid, left = build(low, mid), right = build(mid + 1, high) }
}

long firstAbove(read Node root, long limit) {
    for v in root.values() {
        if v > limit {
            return v
        }
    }
    return -1
}

void main() {
    var built = build(0, 7)
    var root = read built
    if root is not null {
        for v in root.values() {
            print(v)
        }
        print(firstAbove(root, 4))
    }
}
```

```text
0
1
2
3
4
5
6
5
```

`values` goes over the left branch, gives its own value, then goes over the right branch. Each inner loop only
gives its item on, so a value reaches the loop in `main` with one call. The `return` in `firstAbove` leaves the
loop and the function at 5, and every `values` on the way ends with it.

### Items lent, and items owned

```sg
yield read string words(read List<string> xs) {
    for x in read xs {
        yield x
    }
}

yield ref long each(ref List<long> xs) {
    for x in ref xs {
        yield ref x
    }
}

void main() {
    var names = List<string> { "ada", "grace", "al" }
    var longest = read names[0]
    for name in words(read names) {
        if name.length() > longest.length() {
            longest = name
        }
    }
    print(longest)

    var counts = List<long> { 1, 2, 3 }
    for count in each(ref counts) {
        count *= 10
    }
    print(counts)
}
```

```text
grace
[10, 20, 30]
```

An item of `words` is lent out of `names`, so `longest` may keep it after its round. An item of `each` is lent
to change, and writing to `count` writes into the list.

### What the loop may not do

```sg error
yield long multiples(read List<long> xs) {
    for x in read xs {
        if x % 3 == 0 {
            yield x
        }
    }
}

void main() {
    var xs = List<long> { 3, 4, 9 }
    for x in multiples(read xs) {
        xs.add(x)
    }
}
```

```text
error: `xs` cannot be changed or moved while a `for` goes over `xs`
  --> example.sg:12:9
 12 |         xs.add(x)
    |         ^^
  the loop is here:
  --> example.sg:11:14
 11 |     for x in multiples(read xs) {
    |              ^^^^^^^^^^^^^^^^^^
  hint: keep the changes in a list until the loop ends, and apply them after it
```

`multiples` is in the middle of `xs` whenever the body runs, so the body cannot add to it.
