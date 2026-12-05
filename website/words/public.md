---
name: public
kind: keyword
summary: Shows a name to other modules; without it, a name stays inside its own module.
see: use, readonly, struct, union, enum, alias, const
learn: ../docs/learn/book/09-modules.md#public
---

## Forms

| Form | What it is |
|---|---|
| `public struct Name`, `public union Name`, `public enum Name` | a type other modules can name; the variants of a union or an enum come with it |
| `public T name(...) { }` | a function other modules can call |
| `public T field` | a field other modules can read and write |
| `public readonly T field` | a field other modules can only read |
| `public T m(read this)`, `public Name create(...)` | a method, or a constructor, other modules can call |
| `public const T Name = value`, `public static T Name = value` | a const, a static |
| `public alias Name = T` | a second name of a type |
| `extern { public int f(...) }` | a function of C that other modules can call |
| no `public` | the name is seen by the files of its own module only |

## What it means

A module is a folder: every `.sg` file in it. A name written without `public` is seen by every file of its own
module and by no other. With `public` it is seen by the modules that bring it in with `use`, or write it in full
(`accounts.Account`). The rule is the same for types, functions, fields, methods, consts, statics and aliases,
and there are only these two levels. The variants of a union or an enum are seen wherever it is.

A type and its fields are shown one by one. A `public struct` can keep some fields to itself: outside the
module such a field cannot be read or written, and the struct cannot be built field by field, since the outside
could not give that field a value. It is built by a `public` function, usually `create`. This is how a module
keeps a rule true: only its own code can change the field. A `public` field can be written from outside;
`public readonly` lets the outside read it and nothing more.

A `public` name cannot show a type that is not public: a public function that takes or gives a private struct,
or a public field of a private type, is an error that points at both. The private type is found inside another
type too: in a `List`, an array, a slice, a `Task`, a `Channel`, behind a raw pointer.

There is no `private`: a name without `public` already stays inside its module, and the word is refused with that
hint. A field without `public` is seen by every file of its folder. To keep it from those files too, put the type
in a folder of its own, a module of its own under the first (`accounts/ledger/`): the files beside it then see
only what it makes `public`, as any other module does. The folder is the one line that hides a name, so a reader
finds what can touch a field by looking at one folder.

The root of a program, the file given to `sg` or the files of the folder given, has no module name, so no
module can `use` it. `public` is allowed there and changes nothing: a program of one file does not need it. In
a package the `public` names of its modules are what a program sees, and a module in a folder named `internal`
is seen only from inside the folder that holds it. The library is a module too, `std`, and a program sees only
its `public` names. `public` costs nothing when the program runs.

## Examples

### A module and what it shows

```text
bank/
  main.sg
  accounts/
    account.sg
    fees.sg
```

```sg file title="bank/accounts/account.sg"
public struct Account {
    public readonly string owner
    public string? note
    long cents

    public Account create(string owner) {
        return Account { owner = owner, note = null, cents = 0 }
    }

    public void deposit(ref this, long cents) {
        this.cents += cents - fee(cents)
    }

    public long balance(read this) {
        return this.cents
    }
}
```

```sg file title="bank/accounts/fees.sg"
long fee(long cents) {
    if cents < 10000 {
        return 25
    }
    return 0
}
```

```sg file title="bank/main.sg"
use accounts

void main() {
    var account = Account("Ada")
    account.deposit(5000)
    account.deposit(20000)
    account.note = "rent"
    print($"{account.owner}: {account.balance()} cents")
    print(account.note ?? "")
}
```

```text
$ cd bank
$ sg main.sg
Ada: 24975 cents
rent
```

`main.sg` reads `owner` and writes `note`, both public. `cents` has no `public`, so only the `accounts` module
changes it, through `deposit`. `fee` is in another file of the same folder, so `deposit` calls it with nothing
written; `main.sg` cannot call it.

### A field kept from the files beside it

```text
bank/
  main.sg
  accounts/
    transfer.sg
    ledger/
      ledger.sg
```

```sg file title="bank/accounts/ledger/ledger.sg"
public struct Ledger {
    long cents

    public Ledger create() {
        return Ledger { cents = 0 }
    }

    public void add(ref this, long cents) {
        if cents > 0 {
            this.cents += cents
        }
    }

    public long total(read this) {
        return this.cents
    }
}
```

```sg file title="bank/accounts/transfer.sg"
use accounts.ledger

public long moved(long a, long b) {
    var book = Ledger()
    book.add(a)
    book.add(b)
    book.add(-500)
    return book.total()
}
```

```sg file title="bank/main.sg"
use accounts

void main() {
    print(moved(1200, 300))
}
```

```text
$ cd bank
$ sg main.sg
1500
```

`cents` has no `public`, and `Ledger` is alone in `accounts/ledger/`, so `transfer.sg`, a file of `accounts`,
changes it only through `add`, which passes over an amount below zero. Had `Ledger` been a file of `accounts`,
`transfer.sg` could write `book.cents = -500`.

### A library shows its `public` names

```sg
use json

void main() {
    var options = JsonOptions { indent = 2 }
    options.maxDepth = 16
    print($"{options.maxDepth} {options.indent ?? 0}")
    var timeout = Duration.fromSeconds(90)
    print(timeout.milliseconds())
}
```

```text
16 2
90000
```

The fields of `JsonOptions`, of the official package `json`, are public, so a program builds it field by field
and changes it. A `Duration` keeps
its count of nanoseconds to itself: it is made by its functions and read through its methods.

### A union, a const and an alias

```sg file title="savings/rates/plan.sg"
public const int MaxPercent = 5

public union Plan : IFormattable {
    Easy
    Fixed(int years)

    public int percent(read this) {
        return match this {
            Easy => 1
            Fixed(years) => capped(years + 1)
        }
    }
}

int capped(int percent) {
    return percent.min(MaxPercent)
}

public alias Plans = List<Plan>
```

```sg file title="savings/main.sg"
use rates

void main() {
    Plans plans = List<Plan> { Plan.Easy, Plan.Fixed(2), Plan.Fixed(9) }
    for plan in read plans {
        print($"{plan}: {plan.percent()}%")
    }
    print($"at most {MaxPercent}%")
}
```

```text
$ sg savings
Easy: 1%
Fixed(2): 3%
Fixed(9): 5%
at most 5%
```

`Plan.Easy` and `Plan.Fixed` are seen because `Plan` is. A method of a union is public the same way as one of a
struct. `capped` stays inside `rates`, though the public `percent` calls it.

### `public` in a package

A package is a library with an `sg.project` of its own. Here the program `shop` takes the package `money` from
the folder beside it:

```text
shop/
  sg.project
  main.sg
money/
  sg.project
  format.sg
  internal/
    group.sg
```

```text title="shop/sg.project"
require money example.com/ada/money 1.0.0
local money ../money
```

```text title="money/sg.project"
package example.com/ada/money
```

```sg file title="money/format.sg"
use internal

public string euros(long cents) {
    return $"{grouped(cents / 100)}.{cents % 100:d2} EUR".toString()
}
```

```sg file title="money/internal/group.sg"
public string grouped(long whole) {
    if whole < 1000 {
        return $"{whole}".toString()
    }
    return $"{grouped(whole / 1000)},{whole % 1000:d3}".toString()
}
```

```sg file title="shop/main.sg"
use money

void main() {
    print(euros(123456789))
    print(money.euros(5))
}
```

```text
$ cd shop
$ sg main.sg
1,234,567.89 EUR
0.05 EUR
```

The program sees the `public` names of the package's modules, here `euros`. `grouped` is public too, but its
module is in a folder named `internal`, so only `money` and its folders name it: `use money.internal` in
`shop/main.sg` is refused with `` `money.internal` is in a folder `internal`: only the modules inside `money` name it ``.

## What the compiler refuses

### A field that is not public

With the `accounts` module of the first example:

```sg file title="bank/main.sg"
use accounts

void main() {
    var account = Account("Ada")
    account.cents = 1000000
    print(account.balance())
}
```

```text
$ cd bank
$ sg main.sg
error: `cents` is not public: it stays inside the `accounts` module
  --> main.sg:5:13
 5 |     account.cents = 1000000
   |             ^^^^^
```

A function gets its own message, which shows where it is: `print(fee(5000))` gives
`` `fee` exists in the `accounts` module but is not public ``, with the line of `fee` in `accounts/fees.sg`.
Building the struct field by field, `Account { owner = "Ada", note = null, cents = 1000000 }`, gives
`` `cents` is not public, so an `Account` cannot be built field by field outside the `accounts` module ``, with
the hint `` `Account(owner)` ``.

### `private`

```sg error
struct Point {
    private int x
}

void main() {
}
```

```text
error: there is no `private`: a name without `public` stays inside its module
  --> example.sg:2:5
 2 |     private int x
   |     ^^^^^^^
  hint: leave the word out; to hide it from the files beside it too, put the type in a folder of its own
```

### A public function that shows a private type

A file added to `bank/accounts/`:

```sg file title="bank/accounts/statement.sg"
struct Line {
    string text
    long cents
}

public Line opening(read Account account) {
    return Line { text = "opening balance", cents = account.cents }
}
```

```text
$ cd bank
$ sg main.sg
error: `opening` is public, but it shows `Line`, which is not
  --> accounts/statement.sg:6:13
 6 | public Line opening(read Account account) {
   |             ^^^^^^^
  `Line` is defined here, without `public`:
  --> accounts/statement.sg:1:8
 1 | struct Line {
   |        ^^^^
  hint: write `public` in front of `Line`, or take it off `opening`
```

Other modules could call `opening` but could not name what it gives. The check is made in modules only, since
nothing can `use` the root.

### A type of the library built field by field

```sg error
void main() {
    var timeout = Duration { ns = 90000000000 }
    print(timeout)
}
```

```text
error: a `Duration` is made by its functions, not field by field
  --> example.sg:2:19
 2 |     var timeout = Duration { ns = 90000000000 }
   |                   ^^^^^^^^
  hint: `Duration.fromMilliseconds(n)`, `Duration.fromSeconds(n)`
```

### `public` on a test

```sg error
public test "a deposit is counted" {
    assert(25000 - 25 == 24975)
}

void main() {
    print("bank")
}
```

```text
error: a test is not `public`: only the test command runs it
  --> example.sg:1:1
 1 | public test "a deposit is counted" {
   | ^^^^^^
```
