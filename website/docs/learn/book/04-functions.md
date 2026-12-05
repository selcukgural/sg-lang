---
title: Functions
description: Declaring functions, parameters by value, read and ref, returning, recursion, functions as values, functions for any type, and using what a call gives.
sidebar_position: 4
---

# Functions

A function is written as in C and C#: the type it returns, its name, its parameters each with the type first,
and a body in braces. Functions live at the top level of a file, in any order: a function can call one written
below it.

## Declaring and returning

```sg
int square(int x) {
    return x * x
}

void greet(read string name) {
    print($"Hello, {name}")
}

void main() {
    print(square(7))
    greet("Pasha")
    print(cube(3))
}

int cube(int x) {
    return x * square(x)
}
```

It prints:

```text
49
Hello, Pasha
27
```

`void` says a function returns nothing; a `void` function can leave early with a bare `return`. A function
that returns a value must reach a `return` on every path, and the compiler checks it:

```sg error
int sign(int x) {
    if x > 0 {
        return 1
    } else if x < 0 {
        return -1
    }
}

void main() {
    print(sign(3))
}
```

```text
error: `sign` does not return a value on every path; it must return `int`
  --> example.sg:1:5
 1 | int sign(int x) {
   |     ^^^^
```

An `else { return 0 }` at the end makes it whole. Each function has one name: there is no overloading, so
`int f(int x)` and `int f(long x)` in one program are an error (`function f is defined twice`).

## Default values

The last parameters may have default values. A call that leaves them out gets them, as if it had written
them there:

```sg
void connect(read string host, int port = 80, int retries = 3) {
    print($"{host}:{port}, {retries} tries")
}

void main() {
    connect("example.org")
    connect("example.org", 8080)
    connect("example.org", 8080, 5)
}
```

```text
example.org:80, 3 tries
example.org:8080, 3 tries
example.org:8080, 5 tries
```

A call leaves arguments out only at its end, so a parameter after one with a default value needs one too;
there are no named arguments. A default is a value known when the program is compiled, as a const is (a
number, a text, a const, a struct of them), or `null`, an empty collection (`List<int>()`), a literal that
gives no field (`Options {}`), or `CancellationToken.None`. It calls no function, so a call never runs what it
does not show:

```sg error
int roll() {
    return 4
}

void play(int seed = roll()) {
    print(seed)
}

void main() {
    play()
}
```

```text
error: the default value of a parameter calls no function
```

A `ref` parameter has no default value, since it is given a place to change, and neither has a function of C.
A call through a `Func` value gives every argument.

## Parameters by value

A parameter written with only its type is given by value. A number, a `bool`, a `char` and any other value that
can be copied arrives as a copy: the function can change its copy, and the caller's variable stays as it was.

```sg
int countDown(int from) {
    int steps = 0
    while from > 0 {
        from -= 2
        steps += 1
    }
    return steps
}

void main() {
    int start = 9
    print(countDown(start))
    print(start)
}
```

It prints:

```text
5
9
```

A value that owns memory, such as a `string` or a `List`, is not copied: giving it by value *moves* it into the
function, which then owns it, and the caller can no longer use it. That is how a function takes a value to keep.
Most functions only need to look at such a value, or to change it in place, and for that they borrow it.

## `read` and `ref` parameters

`read T` lends a value to look at, and `ref T` lends it to change. The caller writes the same word at the
call, so a reader of the call sees what can happen to each argument:

```sg
void addOne(ref int count) {
    count += 1
}

nint longest(read List<string> names) {
    nint best = 0
    for name in read names {
        best = best.max(name.length())
    }
    return best
}

void main() {
    var count = 1
    addOne(ref count)
    addOne(ref count)
    print(count)

    var names = List<string> { "ada", "grace", "alan" }
    print(longest(read names))
    names.add("barbara")
    print(longest(read names))
}
```

It prints:

```text
3
5
7
```

The borrow lasts for the call. While it lasts, the compiler checks that nothing else changes or frees the
value, so `longest` can never see `names` half changed; and once the call returns, `main` has `names` back
and can add to it. A function cannot write through a `read` borrow:

```sg error
void addOne(read int count) {
    count += 1
}

void main() {
    var count = 1
    addOne(read count)
    print(count)
}
```

```text
error: `count` is a `read` borrow and cannot be written through
  --> example.sg:2:5
 2 |     count += 1
   |     ^^^^^
```

Leaving the word out at the call is an error whose hint is the word:

```sg error
void addOne(ref int count) {
    count += 1
}

void main() {
    var count = 1
    addOne(count)
    print(count)
}
```

```text
error: expected `ref int`, found `int`
  --> example.sg:7:12
 7 |     addOne(count)
   |            ^^^^^
  hint: lend it with `ref`: `ref count`
```

A literal or another value made for the call needs no word when it goes to a `read` parameter:
`greet("Pasha")` above lends the text for the call. A function can also return a `read string` that looks into
a text it was lent, as `trim()` does. [Ownership](./07-ownership.md) has the rules of moving and borrowing in
full.

## Recursion

A function can call itself:

```sg
long factorial(int n) {
    if n <= 1 {
        return 1
    }
    return n * factorial(n - 1)
}

int fibonacci(int n) {
    if n < 2 {
        return n
    }
    return fibonacci(n - 1) + fibonacci(n - 2)
}

void main() {
    print(factorial(20))
    print(fibonacci(20))
}
```

It prints:

```text
2432902008176640000
6765
```

`n * factorial(n - 1)` multiplies an `int` by a `long`, so `n` becomes a `long` on its own. `factorial(21)`
would not fit in a `long`, and stops the program with an overflow panic, as any arithmetic does.

## Functions as values

`Func<int, bool>` is the type of a function that takes an `int` and returns a `bool`: the last type is what it
returns, and `Func<void>` takes nothing and returns nothing. The name of a function is such a value. It can be
given to another function, kept in a variable, a field or a list, and called like a function:

```sg
int twice(int x) {
    return x * 2
}

int square(int x) {
    return x * x
}

bool isEven(int x) {
    return x % 2 == 0
}

int apply(Func<int, int> f, int value) {
    return f(value)
}

int countWhere(read List<int> items, Func<int, bool> keep) {
    int count = 0
    for item in read items {
        if keep(item) {
            count += 1
        }
    }
    return count
}

void main() {
    print(apply(twice, 5))
    Func<int, int> step = square
    print(step(4))
    step = twice
    print(step(4))

    var steps = List<Func<int, int>> { twice, square, twice }
    int value = 3
    for each in read steps {
        value = each(value)
    }
    print(value)

    var numbers = List<int> { 1, 2, 3, 4, 5, 6 }
    print(countWhere(read numbers, isEven))
}
```

It prints:

```text
10
16
8
72
3
```

A `Func` is only the address of a named function. There are no lambdas and no closures, so a `Func` holds no
hidden state, costs nothing to copy, and can go to another task freely. Writing one is an error that says so:

```sg error
int apply(Func<int, int> f, int value) {
    return f(value)
}

void main() {
    print(apply(x => x * 2, 5))
}
```

```text
error: there are no lambdas in the language
  --> example.sg:6:17
 6 |     print(apply(x => x * 2, 5))
   |                 ^^^^
  hint: write a function and pass its name: `apply(double, 5)`
```

The types of a `Func` must match exactly: a `Func<int, bool>` does not go where a `Func<int, int>` is
expected. A `Func` can take borrows too: `Func<read string, nint>` is a function that looks at a text and
returns a length.

A `Func` is called by the name of the variable or the field that holds it, `step(4)` or `this.onClick(...)`.
One in an item of a list, or given by another expression, is kept in a variable first:

```sg error
int twice(int x) {
    return x * 2
}

void main() {
    var steps = List<Func<int, int>> { twice }
    print(steps[0](5))
}
```

```text
error: a `Func` is called by the name of a variable or a field, not as the value of an expression
  --> example.sg:7:11
 7 |     print(steps[0](5))
   |           ^^^^^^^^^^^
  hint: keep it in a variable first: `var h = steps[0]`, then `h(5)`
```

## Functions for any type

A function can be written once for values of any type. The types it leaves open are named between `<` and `>`
after its name, and are written in its signature and its body as any type is:

```sg
T larger<T>(T a, T b) where T : IComparable {
    return a < b ? b : a
}

List<T> twoOf<T>(T first, T second) {
    var items = List<T>()
    items.add(first)
    items.add(second)
    return items
}

void main() {
    print(larger(3, 8))
    print(larger("pear", "apple"))
    print(larger(2.5, 1.5))
    print(twoOf("a", "b"))
    print(twoOf(larger(1, 2), 3))
}
```

It prints:

```text
8
pear
2.5
["a", "b"]
[2, 3]
```

`T` is a type parameter. A call says what it is: `larger(3, 8)` calls `larger` with `T` as `int`, and
`larger("pear", "apple")` with `T` as `string`. The compiler makes a copy of the function for each list of
types it is called with, and each copy is compiled as if it had been written by hand for those types: a
function with type parameters costs nothing when the program runs, and the program grows by a copy for each
list of types.

Inside the function nothing is known of `T` but what its `where` asks for. Without one, a value of `T` can be
moved, lent with `read` and `ref`, kept in a field or a collection, returned and let go of, which is all
`twoOf` does. It is moved as a `string` is: a second use of `first` after `items.add(first)` would be an
error. Each interface in a `where` gives one thing more:

| `where T :` | What a value of `T` can do |
|---|---|
| `ICopyable` | be used again after it was given away: it is copied |
| `IClonable` | `.clone()`, a copy of the whole value |
| `IEquatable` | `==` and `!=`, `a.equals(read b)`, and `contains` and `indexOf` of a `List<T>` |
| `IHashable` | be the key of a `HashMap` or an item of a `HashSet`; it is `IEquatable` too |
| `IComparable` | `<`, `<=`, `>`, `>=`, `a.compare(read b)`, and `sort` of a `List<T>` |
| `IFormattable` | be written by `print` and inside `$"..."` |
| `ISendable` | go to another task: through a `Channel<T>`, out of an `async` function, into a `shared locked T` |

A function with several type parameters has a `where` for each one that needs it, and a `where` may start a
line of its own:

```sg
int countOf<T>(read List<T> items, read T wanted) where T : IEquatable {
    var count = 0
    for item in read items {
        if item == wanted {
            count += 1
        }
    }
    return count
}

HashMap<K, int> tally<K>(read List<K> keys)
    where K : IHashable, IClonable {
    var counts = HashMap<K, int>()
    for key in read keys {
        var before = counts.remove(key) ?? 0
        counts.add(key.clone(), before + 1)
    }
    return counts
}

void main() {
    var words = List<string> { "tea", "milk", "tea" }
    print(countOf(read words, read "tea"))
    print(tally(read words).get("tea") ?? 0)
    print(countOf(read List<int> { 1, 2, 1, 1 }, read 1))
}
```

```text
2
2
3
```

What the body does with a `T` is checked where the function is written, against its `where`, and not at each
call. A body that compares two values of a `T` no `where` asks to be `IComparable` is an error in the function
itself, called or not:

```sg error
T larger<T>(T a, T b) {
    return a < b ? b : a
}

void main() {
    print(larger(1, 2))
}
```

```text
error: `<` puts the values in order, and `T` is not asked to be `IComparable`
  --> example.sg:2:12
 2 |     return a < b ? b : a
   |            ^^^^^
  hint: ask for it after the parameters of the function: `where T : IComparable`
```

A call is then held to the `where`, and the error is at the call:

```sg error
struct Point {
    int x
}

T larger<T>(T a, T b) where T : IComparable {
    return a < b ? b : a
}

void main() {
    var point = larger(Point { x = 1 }, Point { x = 2 })
    print(point.x)
}
```

```text
error: `larger` asks for an `IComparable` type as `T`, and `Point` is not `IComparable`
  --> example.sg:10:24
 10 |     var point = larger(Point { x = 1 }, Point { x = 2 })
    |                        ^^^^^^^^^^^^^^^
  asked for here:
  --> example.sg:5:23
 5 | T larger<T>(T a, T b) where T : IComparable {
   |                       ^^^^^^^^^^^^^^^^^^^^^
  hint: add `: IComparable` to the definition and write `int compare(read this, read Point other)`
```

The types of a call are found from its arguments, in the order they are written: the first argument that
names a type parameter says what it is, and the arguments after it are held to that. A number written in the
program is an `int`, and one with a fraction a `double`. Where the arguments do not say it, or say something
else than is meant, the types are written between `<` and `>` in the call, all of them:

```sg
T larger<T>(T a, T b) where T : IComparable {
    return a < b ? b : a
}

List<T> none<T>() {
    return List<T>()
}

void main() {
    long big = 5_000_000_000
    print(larger(big, 1))
    print(larger<long>(1, big))
    print(larger<double>(1, 2.5))
    var names = none<string>()
    names.add("first")
    print(names)
}
```

```text
5000000000
5000000000
2.5
["first"]
```

`larger(1, big)` is an error: the `1` says that `T` is `int`, and `big` is a `long`. So is `none()` with no
type written, since nothing but the arguments of a call says what `T` is, not even the variable its value goes
to.

The type in the place of a type parameter is one a value has for itself: a number, a text, a struct, a union,
an enum, a tuple, an array, a collection, a `T*`, a `T?`, a `shared T`. A borrow (`read T`, a slice) and a
type that carries one are not, since the function may keep the value or return it; nor is a `Task`, which the
code that started it waits for.

A struct has type parameters too, `struct Stack<T>`: the chapter on
[structs](05-structs-and-enums.md#structs-for-any-type) shows them. A union, a method (beyond the type
parameters of its struct) and an alias have none of their own. A `where` asks for an interface of your own too
([interfaces of your own](05-structs-and-enums.md#interfaces-of-your-own)). There is no
arithmetic on a `T` (no `where` asks for a number), and a `T` is not made by its name (`T()`); the name of
such a function is not a `Func` value either, since it is many functions. The reference pages of `f<T>` and
`where` list every form and every error.

## Using what a call gives

A value that a call returns must be used: kept, passed on, or compared. A call whose value is dropped is an
error, because a value that nobody looks at is usually a mistake, such as an error never checked or a new text
taken for a change in place:

```sg error
int square(int x) {
    return x * x
}

void main() {
    square(4)
}
```

```text
error: the `int` that `square` gives is not used
  --> example.sg:6:5
 6 |     square(4)
   |     ^^^^^^^^^
  hint: keep it: `var value = square(4)`; to drop it on purpose, `_ = square(4)`
```

The same rule catches a method that returns a new value instead of changing its own:

```sg error
void main() {
    var name = "Pasha"
    name.replaceAll("P", "B")
    print(name)
}
```

```text
error: the new text that `replaceAll` gives is not used: it leaves `name` as it was
  --> example.sg:3:5
 3 |     name.replaceAll("P", "B")
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^
  hint: to change `name`, assign the new text to it: `name = name.replaceAll("P", "B")`
```

When a value really is not needed, `_ =` drops it on purpose, and a reader sees that it was meant:

```sg
int square(int x) {
    return x * x
}

void main() {
    _ = square(4)
    _ = int.parse("not a number")
    print("done")
}
```

It prints:

```text
done
```

The rule has no exceptions; it holds for every function and method, a `Result` included.
