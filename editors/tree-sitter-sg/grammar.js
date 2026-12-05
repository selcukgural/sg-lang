/**
 * @file Tree-sitter grammar for the SG language (`*.sg`).
 *
 * The source of truth is the compiler's own front end, `interpreter/src/lexer.rs` and
 * `interpreter/src/parser.rs`. This grammar follows them, and `check-corpus.js` holds it to
 * them: every `.sg` file of the repository that the compiler parses must parse here too.
 *
 * Three things of SG shape the grammar:
 *
 * 1. A line end ends a statement. The compiler's lexer drops the line end inside `(` and `[`,
 *    after a token that cannot end a statement, and when the next line starts with a dot.
 *    Here the line end is an external token (`_newline`, `src/scanner.c`) that is asked for
 *    only where the grammar can end a statement, a member or an arm, which gives the first
 *    two rules for free; the scanner itself looks ahead for the dot.
 *
 * 2. Types and values are written with the same signs (`a < b`, `a[3]`, `a * b`, `a ? b : c`,
 *    `(a)b`), and the compiler tells them apart by reading ahead. Here both readings are
 *    followed side by side (the `conflicts` below) until one of them fails.
 *
 * 3. Many words of the language are words only where they stand (`from`, `with`, `select`,
 *    `vector`, the names of the number types ...) and names everywhere else. Tree-sitter
 *    reads such a word as the keyword only where the grammar asks for it; the places where
 *    both a keyword and a name can stand are spelled out in `_identifier`, `_name`,
 *    `_field_name` and `_label`.
 *
 * Where the grammar takes more than the compiler does, it does so on purpose: a file that the
 * compiler refuses for its syntax may parse here (any expression is a statement, the words
 * in front of a type come in any order, `{` may start a line), since what an editor needs is
 * a tree for what is being typed, and the compiler tells what is wrong with it.
 *
 * @license MIT OR Apache-2.0
 */

/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

// The binary operators, loosest first, as `binary_in` of the compiler's parser lists them.
// `&`, `^` and `|` bind tighter than a comparison, unlike in C.
const PREC = {
  conditional: 1,
  coalesce: 2,
  or: 3,
  and: 4,
  equality: 5,
  comparison: 6,
  bit_or: 7,
  bit_xor: 8,
  bit_and: 9,
  shift: 10,
  add: 11,
  multiply: 12,
  with: 13,
  unary: 14,
  postfix: 15,
};

const PRIMITIVE_TYPES = [
  'void', 'bool', 'char', 'string',
  'sbyte', 'byte', 'short', 'ushort', 'int', 'uint', 'long', 'ulong', 'nint', 'nuint',
  'float', 'double',
];

const ASSIGNMENT_OPERATORS = ['=', '+=', '-=', '*=', '/=', '%=', '&=', '|=', '^=', '<<=', '>>='];

/**
 * One or more `rule`, separated by commas.
 * @param {RuleOrLiteral} rule
 */
function commaSep1(rule) {
  return seq(rule, repeat(seq(',', rule)));
}

/**
 * Any number of `rule`, separated by commas; a comma may follow the last one.
 * @param {RuleOrLiteral} rule
 */
function commaSepTrailing(rule) {
  return optional(seq(commaSep1(rule), optional(',')));
}

/**
 * Any number of `rule`, one a line: the statements of a block, the members of a struct, the
 * arms of a `match`. A line end may follow the last one.
 * @param {GrammarSymbols<string>} $
 * @param {RuleOrLiteral} rule
 */
function lines($, rule) {
  return optional(seq(rule, repeat(seq($._newline, rule)), optional($._newline)));
}

module.exports = grammar({
  name: 'sg',

  externals: $ => [
    $._newline,
    $.raw_string_literal,
    $._raw_string_start,
    $._raw_string_content,
    $._raw_string_end,
    $._error_sentinel,
  ],

  extras: $ => [/[ \t\r\n]/, $.comment],

  word: $ => $.identifier,

  // Where the parser follows two readings side by side until one fails. Each stands for a
  // place where the compiler itself reads ahead before it decides (`type_len`, `at_array`,
  // `at_collection`, `at_select`, `struct_literals` in its parser).
  conflicts: $ => [
    // A union's body holds fields or variants, and `{` with a name does not say which at once:
    // `Empty` is a variant and `Empty e` a field.
    [$.field_declaration_list, $.enum_variant_list],
    // A name is a value or a type, and what follows it does not say which at once:
    // `a < b` and `List<int>`, `xs[i]` and `Point[4] ps = ...`, `a * b` and `Node* p = ...`,
    // `c ? a : b` and `Node? n = ...`, `(x) - y` and `(Block)code`. It is also where
    // `if ready {` (a value, then the block) parts from `Point { x = 1 }` (a type, then its
    // fields).
    [$._type_identifier, $._identifier],

    // The same for the name of a type of the language: `int? n = ...`, `int[3] xs = ...` and
    // `(int)x` on one side, `int.MaxValue` and a variable named `long` on the other.
    [$._plain_type, $._expression],

    // `(string)` is a value in brackets (a variable may be named `string`) or the type of a
    // cast, `(string)x`: what follows the `)` says.
    [$._expression, $._cast_primitive_type],

    // `a.b` is a field of a value, or a type with its module written in front:
    // `billing.Line line = ...`, `billing.Line { total = 0 }`.
    [$.scoped_type_identifier, $._identifier],

    // `std.` starts all of those, and the language's own collection too: `std.List<int>()`.
    // After the dot, `std.List<int>` is still either the type of a declaration or the type a
    // collection is built by.
    [$.scoped_type_identifier, $._identifier, $._std_type_identifier],
    [$.scoped_type_identifier, $._std_type_identifier],

    // `a.b < c` compares, and `Memory.sizeOf<int>()` calls a function with a type: both start
    // with a field and `<`.
    [$._expression, $.call_expression],

    // `List<int>[4]` is an array standing alone, or the start of more: `List<int>[4] xs = ...`.
    [$._plain_type, $._standalone_array_type],

    // After `List<int>(8)` and `byte[16](0)`, a `{` gives the items, or starts the block of a
    // `for`, a `while`, an `if` or a `match` whose head ends there.
    [$.collection_expression],
    [$.array_expression],

    // `select (token) { ... }` and `select { ... }`, or a function and a value named `select`:
    // `select(1)`, `if select {`.
    [$._identifier, $.select_expression],

    // `lock (queue) as q { }` locks a value in parentheses; `lock (token) -a as x { }` takes a
    // token and then a value.
    [$.lock_statement, $.parenthesized_expression],

    // `vector (` starts the type of a tuple after the word, or calls a function named
    // `vector`.
    [$.vector_type, $._identifier],

    // `Pair<int, int> {` builds a generic struct field by field, or a collection item by item:
    // what follows the `{` says, `first = 1` or `1, 2`.
    [$.struct_expression, $._collection_type],
  ],

  rules: {
    source_file: $ => lines($, $._item),

    // ---------------------------------------------------------------------------------------
    // The top level of a file
    // ---------------------------------------------------------------------------------------

    _item: $ => choice(
      $.use_declaration,
      $.function_declaration,
      $.struct_declaration,
      $.union_declaration,
      $.enum_declaration,
      $.interface_declaration,
      $.alias_declaration,
      $.distinct_declaration,
      $.const_declaration,
      $.const_assert_declaration,
      $.static_declaration,
      $.extern_block,
      $.test_declaration,
    ),

    use_declaration: $ => seq('use', field('module', $.module_path)),

    module_path: $ => seq($.identifier, repeat(seq('.', $.identifier))),

    // `public export async` come in this order; a method of a struct or an enum is the same
    // node, found inside the body of its type. `yield` in front of the type makes an iterator
    // function of it: the type is that of what it gives a `for`.
    function_declaration: $ => seq(
      optional('public'),
      optional('export'),
      optional('async'),
      optional('yield'),
      field('return_type', $._type),
      field('name', $._name),
      optional(field('type_parameters', $.type_parameter_list)),
      field('parameters', $.parameter_list),
      optional(field('sources', $.from_clause)),
      repeat(field('where', $.where_clause)),
      field('body', $.block),
    ),

    // `<T, U>` after the name of a function or of a method: the types each call chooses.
    type_parameter_list: $ => seq('<', commaSep1($.type_parameter), '>'),

    type_parameter: $ => field('name', $._type_identifier),

    // `where T : IComparable, IHashable` after the parameters, one for each type parameter that
    // is asked for an interface. `where` is a word only there, and a name anywhere else.
    // An interface of another module is named with its module in front: `shapes.IShape`.
    where_clause: $ => seq(
      'where',
      field('parameter', $._type_identifier),
      ':',
      commaSep1(field('interface', choice($._type_identifier, $.scoped_type_identifier))),
    ),

    parameter_list: $ => seq(
      '(',
      commaSepTrailing(choice($.parameter, $.self_parameter, $.variadic_parameter)),
      ')',
    ),

    parameter: $ => seq(
      field('type', $._type),
      field('name', $._name),
      optional(seq('=', field('default', $._expression))),
    ),

    // `this`, `read this`, `ref this`, and `this` with the type that holds the struct:
    // `read FolderRef this`.
    self_parameter: $ => seq(
      optional(choice('read', 'ref', field('type', $._type))),
      $.this,
    ),

    // `...` after the parameters of a C function.
    variadic_parameter: _ => '...',

    // `from a, b.source` after the parameters: where a returned borrow comes from.
    from_clause: $ => seq('from', commaSep1($.borrow_source)),

    borrow_source: $ => seq(
      field('parameter', $.identifier),
      optional(seq('.', field('source', $.identifier))),
    ),

    // `struct Stack<T>`, `struct Pair<K, V> : ICopyable where K : IHashable`: a struct written for
    // any types; and `struct Items<from list, T>`, the source of what it borrows first.
    struct_declaration: $ => seq(
      optional('public'),
      repeat(choice($.packed_modifier, $.align_modifier)),
      'struct',
      field('name', $._type_identifier),
      optional(choice(
        field('sources', $.source_parameters),
        field('type_parameters', $.type_parameter_list),
      )),
      optional(field('interfaces', $.interface_list)),
      repeat(field('where', $.where_clause)),
      field('body', $.field_declaration_list),
    ),

    // `union Shape { Circle(int radius)` / `Empty }` holds variants and knows which one it holds;
    // `union Address { uint value` / `byte[4] octets }` holds fields, laid out as C lays them out.
    // `union Option<T>`, `union Either<L, R> : ICopyable where L : IFormattable`: a union of
    // variants written for any types, as a struct is.
    union_declaration: $ => seq(
      optional('public'),
      repeat(choice($.packed_modifier, $.align_modifier)),
      'union',
      field('name', $._type_identifier),
      optional(choice(
        field('sources', $.source_parameters),
        field('type_parameters', $.type_parameter_list),
      )),
      optional(field('interfaces', $.interface_list)),
      repeat(field('where', $.where_clause)),
      field('body', choice($.field_declaration_list, $.enum_variant_list)),
    ),

    packed_modifier: $ => seq('packed', optional(seq('(', $.integer_literal, ')'))),

    align_modifier: $ => seq('align', '(', $.integer_literal, ')'),

    // `<from source>` after the name of a type that carries a borrow; the type parameters of a
    // generic struct come after the sources: `<from list, T>`.
    source_parameters: $ => seq('<', commaSep1($.source_parameter), repeat(seq(',', $.type_parameter)), '>'),

    source_parameter: $ => seq('from', field('name', $.identifier)),

    // `: ICopyable, unsafe ISendable`, and for an enum the type of its numbers first: `: byte`.
    interface_list: $ => seq(
      ':',
      commaSep1(choice($.primitive_type, seq(optional('unsafe'), $._type_identifier), $.scoped_type_identifier)),
    ),

    // `interface IShape : INamed { double area(read this) }`: the signatures of the methods a
    // type has that names the interface after its `:`, and the interfaces it is over.
    interface_declaration: $ => seq(
      optional('public'),
      'interface',
      field('name', $._type_identifier),
      optional(field('interfaces', $.interface_list)),
      field('body', $.signature_list),
    ),

    signature_list: $ => seq(
      '{',
      lines($, $.function_signature),
      '}',
    ),

    field_declaration_list: $ => seq(
      '{',
      lines($, choice($.field_declaration, $.function_declaration)),
      '}',
    ),

    // `public readonly align(16) float[4] lanes`, `uint version : 4`, `int port = 80`.
    field_declaration: $ => seq(
      optional('public'),
      optional('readonly'),
      optional($.align_modifier),
      field('type', $._type),
      field('name', $._field_name),
      optional(seq(':', field('bits', $.integer_literal))),
      optional(seq('=', field('default', $._expression))),
    ),

    // `flags enum Access : uint { Read` / `Write }`: `flags` is a word only in front of `enum`.
    enum_declaration: $ => seq(
      optional('public'),
      optional('flags'),
      'enum',
      field('name', $._type_identifier),
      optional(field('sources', $.source_parameters)),
      optional(field('interfaces', $.interface_list)),
      field('body', $.enum_variant_list),
    ),

    enum_variant_list: $ => seq(
      '{',
      lines($, choice($.enum_variant, $.function_declaration)),
      '}',
    ),

    // `Empty`, `Circle(int radius)`, `Image = 0x2C`.
    enum_variant: $ => seq(
      field('name', $.identifier),
      optional(choice(
        field('fields', $.variant_field_list),
        seq('=', field('value', $._expression)),
      )),
    ),

    variant_field_list: $ => seq('(', commaSepTrailing($.variant_field), ')'),

    variant_field: $ => seq(field('type', $._type), field('name', $._field_name)),

    alias_declaration: $ => seq(
      optional('public'),
      'alias',
      field('name', $._type_identifier),
      '=',
      field('type', $._type),
    ),

    // `distinct UserId = long`: a number type under a name of its own.
    distinct_declaration: $ => seq(
      optional('public'),
      'distinct',
      field('name', $._type_identifier),
      '=',
      field('type', $._type),
    ),

    // `const int BlockSize = 4096`, `const int[] Primes = { 2, 3, 5, 7 }`; also a statement.
    const_declaration: $ => seq(
      optional('public'),
      'const',
      field('type', $._type),
      field('name', $._name),
      '=',
      field('value', choice($._expression, $.initializer_list)),
    ),

    // `const assert(Memory.sizeOf<Header>() == 16, "the header is 16 bytes")`
    const_assert_declaration: $ => seq('const', 'assert', field('arguments', $.argument_list)),

    // `static Table Crc = makeCrcTable()`, `static locked Config Settings = ...`; also a statement.
    static_declaration: $ => seq(
      optional('public'),
      'static',
      optional('locked'),
      field('type', $._type),
      field('name', $._name),
      '=',
      field('value', $._expression),
    ),

    // `extern "z", "zlib" { ... }`: the functions, variables and types of C.
    extern_block: $ => seq(
      'extern',
      optional(commaSep1(field('library', $.string_literal))),
      field('body', $.declaration_list),
    ),

    declaration_list: $ => seq(
      '{',
      lines($, choice($.function_signature, $.extern_variable_declaration, $.extern_struct_declaration)),
      '}',
    ),

    // A function of C in an `extern` block, and a method in an interface: a function without
    // its body. Only the method of an interface says where a borrow it gives comes from.
    function_signature: $ => seq(
      optional('public'),
      field('return_type', $._type),
      field('name', $._name),
      field('parameters', $.parameter_list),
      optional(field('sources', $.from_clause)),
    ),

    // `int opterr`: a variable of C.
    extern_variable_declaration: $ => seq(
      optional('public'),
      field('type', $._type),
      field('name', $._name),
    ),

    // `struct sqlite3`: a type of C seen only behind a raw pointer.
    extern_struct_declaration: $ => seq(
      optional('public'),
      'struct',
      field('name', $._type_identifier),
    ),

    // `test "name" { ... }`, or the example of a declaration of the file: `test half { ... }`,
    // `test Path.join { ... }` (choice 2802).
    test_declaration: $ => seq('test', field('name', choice($.string_literal, $.example_name)), field('body', $.block)),

    // The name of the declaration an example is of: a name, or a type and its method. More names joined by
    // dots are read as the compiler reads them (`test shop.Point.sum`), and refused by its checker.
    example_name: $ => seq(repeat(seq(field('owner', $.identifier), '.')), field('name', $.identifier)),

    // ---------------------------------------------------------------------------------------
    // Types
    // ---------------------------------------------------------------------------------------

    // `[read | ref] [shared | weak [checked | locked]] {raw | atomic} [vector] Name[<...>] {* ? [] [N]}`
    // A word in front holds all that follows it: `read int[]` lends a slice.
    _type: $ => choice($.reference_type, $._owned_type),

    // A type that does not start with `read` or `ref`: what a variable is declared with.
    _owned_type: $ => choice(
      $.shared_type,
      $.weak_type,
      $.raw_pointer_type,
      $.atomic_type,
      $.vector_type,
      $._plain_type,
    ),

    // A type with no word in front: what `*`, `?` and `[ ]` are written after.
    _plain_type: $ => choice(
      $.primitive_type,
      $._type_identifier,
      $.scoped_type_identifier,
      $.generic_type,
      $.pointer_type,
      $.nullable_type,
      $.array_type,
      $.slice_type,
      $.tuple_type,
    ),

    // `(int, string)`, `(int quotient, int remainder)`: two items or more, every one named or
    // none.
    tuple_type: $ => seq('(', $.tuple_item, repeat1(seq(',', $.tuple_item)), ')'),

    tuple_item: $ => seq(field('type', $._type), optional(field('name', $._field_name))),

    reference_type: $ => seq(choice('read', 'ref'), field('type', $._owned_type)),

    shared_type: $ => seq('shared', optional(choice('checked', 'locked')), field('type', $._owned_type)),

    weak_type: $ => seq('weak', optional(choice('checked', 'locked')), field('type', $._owned_type)),

    raw_pointer_type: $ => seq('raw', field('type', $._owned_type)),

    atomic_type: $ => seq('atomic', field('type', $._owned_type)),

    vector_type: $ => seq('vector', field('type', $._plain_type)),

    primitive_type: _ => token(choice(...PRIMITIVE_TYPES)),

    _type_identifier: $ => alias($.identifier, $.type_identifier),

    // `billing.Line`: a type with its module written in front.
    scoped_type_identifier: $ => seq(
      repeat1(seq(field('module', choice($.identifier, alias('std', $.identifier))), '.')),
      field('name', $._type_identifier),
    ),

    generic_type: $ => seq(
      field('type', choice($._type_identifier, $.scoped_type_identifier)),
      field('type_arguments', $.type_arguments),
    ),

    type_arguments: $ => seq('<', commaSep1($._type), '>'),

    pointer_type: $ => seq(field('type', $._plain_type), '*'),

    nullable_type: $ => seq(field('type', $._plain_type), '?'),

    slice_type: $ => seq(field('element', $._plain_type), '[', ']'),

    // `int[8]`, `byte[BlockSize]`, `int[3][4]`: each `[N]` is written after what it counts.
    array_type: $ => seq(
      field('element', $._plain_type),
      '[',
      field('length', choice($.integer_literal, $.identifier, $.scoped_identifier)),
      ']',
    ),

    scoped_identifier: $ => seq($.identifier, repeat1(seq('.', $.identifier))),

    // ---------------------------------------------------------------------------------------
    // Statements
    // ---------------------------------------------------------------------------------------

    block: $ => seq('{', lines($, $._statement), '}'),

    _statement: $ => choice(
      $.variable_declaration,
      $.const_declaration,
      $.const_assert_declaration,
      $.static_declaration,
      $.assignment_statement,
      $.if_statement,
      $.while_statement,
      $.for_statement,
      $.labeled_statement,
      $.as_statement,
      $.lock_statement,
      $.unsafe_statement,
      $.return_statement,
      $.yield_statement,
      $.break_statement,
      $.continue_statement,
      $._expression,
    ),

    // `var x = e`, `int x = e`, and `var (q, r) = e`, which takes a tuple apart.
    variable_declaration: $ => seq(
      choice(
        seq(choice('var', field('type', $._owned_type)), field('name', $._name)),
        seq('var', field('pattern', $.tuple_pattern)),
      ),
      '=',
      field('value', $._expression),
    ),

    // `(q, r)`, `((a, b), _)`: a name for each item, at its place. In a `match` and after
    // `is` any pattern tests an item: `(0, _)`, `(Ok(n), null)`.
    tuple_pattern: $ => seq('(', $._pattern, repeat1(seq(',', $._pattern)), ')'),

    // `x = e`, `a.b += e`, `xs[i] <<= 1`, `_ = e`. The left side is a variable, a field or
    // an item.
    assignment_statement: $ => seq(
      field('left', choice(
        $._identifier,
        $.primitive_type,
        $.this,
        $.member_expression,
        $.index_expression,
        $.parenthesized_expression,
      )),
      field('operator', choice(...ASSIGNMENT_OPERATORS)),
      field('right', $._expression),
    ),

    if_statement: $ => seq(
      'if',
      field('condition', $._expression),
      field('consequence', $.block),
      optional(seq('else', field('alternative', choice($.block, $.if_statement)))),
    ),

    while_statement: $ => seq(
      'while',
      field('condition', $._expression),
      field('body', $.block),
    ),

    // `for i in 0..n`, `for i in (0..n).reversed()`, `for x in read xs`
    for_statement: $ => seq(
      'for',
      field('variable', $._name),
      'in',
      field('iterable', choice($._expression, $.range_expression, $.reversed_range_expression)),
      field('body', $.block),
    ),

    reversed_range_expression: $ => seq(
      '(',
      $.range_expression,
      ')',
      '.',
      field('method', $._field_identifier),
      '(',
      ')',
    ),

    // `outer: for ...`, `outer: while ...`
    labeled_statement: $ => seq(
      field('label', $._label),
      ':',
      field('body', choice($.for_statement, $.while_statement)),
    ),

    // The name of a loop. Where it is declared a statement could start too, so the words
    // that start one there and are names all the same are spelled out.
    _label: $ => choice(
      alias($.identifier, $.label),
      alias(choice('select', 'vector', 'std', 'ended', 'cancelled'), $.label),
      alias($.primitive_type, $.label),
      alias($.this, $.label),
    ),

    // `read folder as f { ... }`, `ref folder as f { ... }`: what a shared value holds, lent
    // under a name for the block. The value is the borrow as it is written (`read folder`),
    // so the rule shares its start with a `read` that is a value of its own. When an operator
    // follows (`read a ?? b as f { }`, which is rare) the tree groups `read a` first, where
    // the compiler lends all of `a ?? b`.
    as_statement: $ => seq(
      field('value', $._expression),
      'as',
      field('name', $._name),
      field('body', $.block),
    ),

    // `lock a as x, b as y when c { ... }`, `await lock ...`, and with a token in parentheses
    // `lock (read token) queue as q when ... { ... } cancelled { ... }`.
    lock_statement: $ => seq(
      optional('await'),
      'lock',
      optional(seq('(', field('token', $._expression), ')')),
      commaSep1($.lock_item),
      optional(seq('when', field('condition', $._expression))),
      field('body', $.block),
      optional(seq('cancelled', field('cancelled', $.block))),
    ),

    lock_item: $ => seq(field('value', $._expression), 'as', field('name', $._name)),

    unsafe_statement: $ => seq('unsafe', field('body', $.block)),

    return_statement: $ => seq('return', optional($._expression)),

    // `yield x` in an iterator function: a round of the `for` that goes over it.
    yield_statement: $ => seq('yield', $._expression),

    break_statement: $ => seq('break', optional($._label)),

    continue_statement: $ => seq('continue', optional($._label)),

    // ---------------------------------------------------------------------------------------
    // Expressions
    // ---------------------------------------------------------------------------------------

    _expression: $ => choice(
      $._identifier,
      $.primitive_type,
      $.this,
      $.integer_literal,
      $.float_literal,
      $.boolean_literal,
      $.null_literal,
      $.char_literal,
      $.string_literal,
      $.interpolated_string,
      $.raw_string_literal,
      $.interpolated_raw_string,
      $.parenthesized_expression,
      $.tuple_expression,
      $.unary_expression,
      $.binary_expression,
      $.is_expression,
      $.conditional_expression,
      $.coalesce_expression,
      $.with_expression,
      $.new_expression,
      $.share_expression,
      $.weak_expression,
      $.atomic_expression,
      $.await_expression,
      $.unsafe_expression,
      $.try_expression,
      $.borrow_expression,
      $.cast_expression,
      $.call_expression,
      $.member_expression,
      $.index_expression,
      $.struct_expression,
      $.collection_expression,
      $.array_expression,
      $.match_expression,
      $.select_expression,
    ),

    // A name where a value stands. `select`, `vector` and `std` start a `select`, a type and
    // a collection of the language there (`std.List<int>()`), `ended` and `cancelled` an arm
    // of a `select`, and all are names when nothing of the kind follows.
    _identifier: $ => choice(
      $.identifier,
      alias(choice('select', 'vector', 'std', 'ended', 'cancelled'), $.identifier),
    ),

    // A name that is declared: a variable, a parameter, a function. `with` and `as` are words
    // after a value (`p with { }`, `read x as y { }`) and names anywhere else; at the start
    // of a statement, where what stands before them may be a value or the type of a
    // declaration (`long as = 1`), both readings are spelled out.
    _name: $ => choice(
      $.identifier,
      alias(choice('with', 'as'), $.identifier),
    ),

    // The name of a field where it is declared.
    _field_name: $ => choice(
      alias($.identifier, $.field_identifier),
      alias(choice('with', 'as'), $.field_identifier),
    ),

    _field_identifier: $ => alias($.identifier, $.field_identifier),

    this: _ => 'this',

    parenthesized_expression: $ => seq('(', $._expression, ')'),

    // `(a, b)`: a comma makes a tuple of what is in parentheses.
    tuple_expression: $ => seq('(', $._expression, repeat1(seq(',', $._expression)), ')'),

    unary_expression: $ => prec(PREC.unary, seq(
      field('operator', choice('-', '!', '~')),
      field('operand', $._expression),
    )),

    binary_expression: $ => {
      /** @type {[RuleOrLiteral, number][]} */
      const table = [
        ['||', PREC.or],
        ['&&', PREC.and],
        ['==', PREC.equality],
        ['!=', PREC.equality],
        ['<', PREC.comparison],
        ['<=', PREC.comparison],
        ['>', PREC.comparison],
        ['>=', PREC.comparison],
        ['|', PREC.bit_or],
        ['^', PREC.bit_xor],
        ['&', PREC.bit_and],
        ['<<', PREC.shift],
        ['>>', PREC.shift],
        ['+', PREC.add],
        ['-', PREC.add],
        ['*', PREC.multiply],
        ['/', PREC.multiply],
        ['%', PREC.multiply],
      ];
      return choice(...table.map(([operator, precedence]) => prec.left(precedence, seq(
        field('left', $._expression),
        field('operator', operator),
        field('right', $._expression),
      ))));
    },

    // `x is null`, `x is not null`, `x is Circle(r)`, `x is not Circle`, `pair is (0, y)`
    is_expression: $ => prec.left(PREC.comparison, seq(
      field('value', $._expression),
      'is',
      optional('not'),
      field('pattern', $._pattern),
    )),

    // `c ? a : b`: loosest of all, and groups to the right.
    conditional_expression: $ => prec.right(PREC.conditional, seq(
      field('condition', $._expression),
      '?',
      field('consequence', $._expression),
      ':',
      field('alternative', $._expression),
    )),

    // `a ?? b`, and `a ?? return e`: only `return` leaves from the right of `??`.
    coalesce_expression: $ => prec.right(PREC.coalesce, seq(
      field('left', $._expression),
      '??',
      field('right', choice($._expression, $.return_expression)),
    )),

    return_expression: $ => prec.right(seq('return', optional($._expression))),

    // `p with { x = 3 }`: tighter than any binary operator, looser than a prefix.
    with_expression: $ => prec.left(PREC.with, seq(
      field('value', $._expression),
      'with',
      field('body', $.field_initializer_list),
    )),

    // `new Node { ... }`, `new shared Node { ... }`, `new shared locked 0`
    new_expression: $ => prec(PREC.unary, seq(
      'new',
      optional(seq('shared', optional(choice('checked', 'locked')))),
      field('value', $._expression),
    )),

    share_expression: $ => prec(PREC.unary, seq('share', field('value', $._expression))),

    weak_expression: $ => prec(PREC.unary, seq('weak', field('value', $._expression))),

    atomic_expression: $ => prec(PREC.unary, seq('atomic', field('value', $._expression))),

    await_expression: $ => prec(PREC.unary, seq('await', field('value', $._expression))),

    unsafe_expression: $ => prec(PREC.unary, seq('unsafe', field('value', $._expression))),

    try_expression: $ => prec(PREC.unary, seq('try', field('value', $._expression))),

    // `read x`, `ref x`: lends the value.
    borrow_expression: $ => prec(PREC.unary, seq(
      choice('read', 'ref'),
      field('value', $._expression),
    )),

    // `(int)x`, `(Block)code`, `(raw byte)p`, `(CFunc<int, int>)p`, `(ref State)data`,
    // `(vector byte[16])items`. `(a) - b` reads both as a cast of `-b` and as a subtraction:
    // the compiler takes the cast only for a type of the language (`(long)-1`), so that one
    // is preferred to the subtraction, and the subtraction to any other cast.
    cast_expression: $ => choice(
      prec.dynamic(1, prec(PREC.unary, seq(
        '(',
        field('type', $._cast_primitive_type),
        ')',
        field('value', $._expression),
      ))),
      prec.dynamic(-1, prec(PREC.unary, seq(
        '(',
        field('type', choice(
          $.reference_type,
          $.shared_type,
          $.weak_type,
          $.raw_pointer_type,
          $.atomic_type,
          $.vector_type,
          $._type_identifier,
          $.scoped_type_identifier,
          $.generic_type,
          $.pointer_type,
          $.nullable_type,
          $.array_type,
          $.slice_type,
        )),
        ')',
        field('value', $._expression),
      ))),
    ),

    // A rule of its own, so that `(string)` stays open as a value in brackets (a variable may
    // be named `string`) until what follows it is seen.
    _cast_primitive_type: $ => $.primitive_type,

    // `name(args)` and `value.name(args)`: nothing else is called. `Memory.sizeOf<int>()` and
    // its kin take a type between `<` and `>`.
    call_expression: $ => choice(
      prec(PREC.postfix, seq(
        field('function', choice(
          $._identifier,
          alias($.primitive_type, $.identifier),
          $.this,
          $.member_expression,
        )),
        field('arguments', $.argument_list),
      )),
      // No precedence of its own: `a.b < c` must stay open as a comparison until the `>` and
      // the `(` are seen, so both readings are followed (see `conflicts`). When both hold,
      // `a.b < c > (d)`, this one is taken, as the compiler takes it.
      prec.dynamic(1, seq(
        field('function', $.member_expression),
        field('type_arguments', $.type_arguments),
        field('arguments', $.argument_list),
      )),
    ),

    argument_list: $ => seq('(', commaSepTrailing($._expression), ')'),

    // `a.b`, `a?.b`, and a function of a collection type: `List<byte>.repeat(0, n)`.
    member_expression: $ => prec(PREC.postfix, seq(
      field('object', choice($._expression, $._collection_type, alias($._scoped_generic_type, $.generic_type))),
      choice('.', '?.'),
      // `pair.0`: an item of a tuple, by its place.
      field('property', choice($._field_identifier, alias($.integer_literal, $.field_identifier))),
    )),

    // `xs[i]`, `xs[^1]`, `text[a..b]`, `text[..b]`, `text[a..]`, `text[..]`
    index_expression: $ => prec(PREC.postfix, seq(
      field('object', $._expression),
      '[',
      field('index', choice($._expression, $.from_end_expression, $.range_expression)),
      ']',
    )),

    // `^n`: counted from the end of what is indexed; only between `[ ]`.
    from_end_expression: $ => seq('^', $._expression),

    // `a..b` at the head of a `for` and between `[ ]`; a range is not a value.
    range_expression: $ => choice(
      seq(
        field('start', choice($._expression, $.from_end_expression)),
        '..',
        optional(field('end', choice($._expression, $.from_end_expression))),
      ),
      seq('..', optional(field('end', choice($._expression, $.from_end_expression)))),
    ),

    // `Point { x = 3, y = 4 }`, `billing.Line { ... }`
    // And a generic struct with its types written: `Pair<int, string> { first = 1, second = "a" }`.
    struct_expression: $ => seq(
      field('type', choice(
        $._type_identifier,
        $.scoped_type_identifier,
        alias($._plain_generic_type, $.generic_type),
        alias($._scoped_generic_type, $.generic_type),
      )),
      field('body', $.field_initializer_list),
    ),

    field_initializer_list: $ => seq('{', commaSepTrailing($.field_initializer), '}'),

    field_initializer: $ => seq(
      field('name', $._field_identifier),
      '=',
      field('value', $._expression),
    ),

    // `List<int>()`, `List<int> { 1, 2 }`, `HashMap<string, int> { {"x", 10}, {"y", 20} }`.
    // `a < b > (c)` reads this way too, as it does to the compiler and in C#.
    collection_expression: $ => prec.dynamic(2, seq(
      field('type', $._collection_type),
      choice(
        seq(field('arguments', $.argument_list), optional(field('body', $.initializer_list))),
        field('body', $.initializer_list),
      ),
    )),

    // The type a collection is built by: a name and `<...>`, or the language's own type
    // written with its module, `std.List<int>`. Any other name with dots before `<` is a
    // function called with a type (`Memory.sizeOf<int>()`), as the compiler reads it.
    _collection_type: $ => choice(
      alias($._plain_generic_type, $.generic_type),
      alias($._std_generic_type, $.generic_type),
    ),

    _plain_generic_type: $ => seq(
      field('type', $._type_identifier),
      field('type_arguments', $.type_arguments),
    ),

    _std_generic_type: $ => seq(
      field('type', alias($._std_type_identifier, $.scoped_type_identifier)),
      field('type_arguments', $.type_arguments),
    ),

    // A generic struct of a module written with its types where a value is: `boxes.Stack<int> {
    // ... }`, `boxes.Stack<int>.create()`.
    _scoped_generic_type: $ => seq(
      field('type', $.scoped_type_identifier),
      field('type_arguments', $.type_arguments),
    ),

    _std_type_identifier: $ => seq(
      field('module', alias('std', $.identifier)),
      '.',
      field('name', $._type_identifier),
    ),

    // `int[3] { 1, 2, 3 }`, `byte[16](255)`, `int[2][3] { {1, 2, 3}, {4, 5, 6} }`, and with
    // nothing after it where what is counted can only be a type: `int?[4]`. (`long[4]` reads
    // like an index, as it does to the compiler: only the checker knows that `long` is a type.)
    array_expression: $ => choice(
      seq(
        field('type', choice($.array_type, $.slice_type)),
        choice(
          seq(field('arguments', $.argument_list), optional(field('body', $.initializer_list))),
          field('body', $.initializer_list),
        ),
      ),
      field('type', alias($._standalone_array_type, $.array_type)),
    ),

    _standalone_array_type: $ => seq(
      field('element', choice($.nullable_type, $.pointer_type, $.generic_type)),
      '[',
      field('length', choice($.integer_literal, $.identifier, $.scoped_identifier)),
      ']',
    ),

    // `{ 1, 2 }`, `{ {"x", 10}, {"y", 20} }`, `{ {1, 2, 3}, {4, 5, 6} }`
    initializer_list: $ => seq(
      '{',
      commaSepTrailing(choice($._expression, $.initializer_list)),
      '}',
    ),

    match_expression: $ => seq(
      'match',
      field('value', $._expression),
      field('body', $.match_block),
    ),

    match_block: $ => seq('{', lines($, $.match_arm), '}'),

    // `pattern [when condition] => body`: a block, a statement, or the value of the arm.
    match_arm: $ => seq(
      field('pattern', $._pattern),
      optional(seq('when', field('guard', $._expression))),
      '=>',
      field('body', choice($.block, $._statement)),
    ),

    // `select { ... }`, `select (read token) { ... }`
    select_expression: $ => seq(
      'select',
      optional(seq('(', field('token', $._expression), ')')),
      field('body', $.select_block),
    ),

    select_block: $ => seq('{', lines($, $.select_arm), '}'),

    // `ended => ...`, `cancelled => ...`, a receive `ch.receive() as x => ...`, or a send
    // `ch.send(x) => ...`. The two words are taken as the words when `=>` follows them, as
    // the compiler takes them; a value named `ended` can still start a receive or a send.
    select_arm: $ => choice(
      prec(1, seq(
        choice('ended', 'cancelled'),
        '=>',
        field('body', choice($.block, $._statement)),
      )),
      seq(
        field('operation', $._expression),
        optional(seq('as', field('name', $._name))),
        '=>',
        field('body', choice($.block, $._statement)),
      ),
    ),

    // ---------------------------------------------------------------------------------------
    // Patterns
    // ---------------------------------------------------------------------------------------

    _pattern: $ => choice($._single_pattern, $.or_pattern),

    _single_pattern: $ => choice(
      $.wildcard_pattern,
      $.binding_pattern,
      $.variant_pattern,
      $.tuple_pattern,
      $.range_pattern,
      $.identifier,
      $.null_literal,
      $.boolean_literal,
      $.char_literal,
      $.string_literal,
      $.raw_string_literal,
      $.integer_literal,
      $.negative_literal,
    ),

    wildcard_pattern: _ => '_',

    // `var other`: takes whatever is left.
    binding_pattern: $ => seq('var', field('name', $.identifier)),

    // `Circle(r)`, `Add(Number(a), _)`. A variant that carries nothing is a name alone, and
    // inside the parentheses a name alone takes the value.
    variant_pattern: $ => seq(
      field('name', $.identifier),
      field('arguments', $.pattern_arguments),
    ),

    pattern_arguments: $ => seq('(', commaSepTrailing($._pattern), ')'),

    // `Add(_, _) or Multiply(_, _)`
    or_pattern: $ => seq($._single_pattern, repeat1(seq('or', $._single_pattern))),

    // `'a'..='z'`, `0..=9`
    range_pattern: $ => seq(
      field('start', choice($.char_literal, $.integer_literal, $.negative_literal)),
      '..=',
      field('end', choice($.char_literal, $.integer_literal, $.negative_literal)),
    ),

    negative_literal: $ => seq('-', $.integer_literal),

    // ---------------------------------------------------------------------------------------
    // Tokens
    // ---------------------------------------------------------------------------------------

    identifier: _ => /[A-Za-z_][A-Za-z0-9_]*/,

    boolean_literal: _ => choice('true', 'false'),

    null_literal: _ => 'null',

    // `42`, `0xde`, `0o755`, `0b1010`, with `_` between digits.
    integer_literal: _ => token(choice(
      /0x[0-9A-Za-z_]+/,
      /0o[0-9A-Za-z_]+/,
      /0b[0-9A-Za-z_]+/,
      /[0-9][0-9_]*/,
    )),

    // Digits on both sides of the point, an exponent, or both: `1.5`, `1e9`, `6.674_30e-11`.
    float_literal: _ => token(choice(
      /[0-9][0-9_]*\.[0-9][0-9_]*(e[+-]?[0-9][0-9_]*)?/,
      /[0-9][0-9_]*e[+-]?[0-9][0-9_]*/,
    )),

    char_literal: $ => seq(
      '\'',
      choice($.escape_sequence, token.immediate(/[^'\\\n]/)),
      token.immediate('\''),
    ),

    // `\n \t \r \0 \\ \" \' \u{1F600}`
    escape_sequence: _ => token.immediate(seq(
      '\\',
      choice(/u\{[0-9A-Fa-f]{1,6}\}/, /[^\n]/),
    )),

    string_literal: $ => seq(
      '"',
      repeat(choice($.string_content, $.escape_sequence)),
      token.immediate('"'),
    ),

    string_content: _ => token.immediate(prec(1, /[^"\\\n]+/)),

    // `$"{name} is {age,3} years, {ratio:F2}"`
    interpolated_string: $ => seq(
      '$"',
      repeat(choice(
        alias($._interpolated_string_content, $.string_content),
        $.escape_sequence,
        alias($._brace_escape, $.escape_sequence),
        $.interpolation,
      )),
      token.immediate('"'),
    ),

    _interpolated_string_content: _ => token.immediate(prec(1, /[^"\\{}\n]+/)),

    // `{{` and `}}` are the braces themselves.
    _brace_escape: _ => token.immediate(choice('{{', '}}')),

    // `$"""..."""`: a raw text with values put into it. Nothing in it is an escape but `{{`
    // and `}}`. The scanner reads its quotes and its text.
    interpolated_raw_string: $ => seq(
      $._raw_string_start,
      repeat(choice(
        alias($._raw_string_content, $.string_content),
        alias($._brace_escape, $.escape_sequence),
        $.interpolation,
      )),
      $._raw_string_end,
    ),

    // `{value}`, `{value,8}` (a width), `{value:X2}` (a format)
    interpolation: $ => seq(
      token.immediate('{'),
      $._expression,
      optional(seq(',', field('width', $.interpolation_width))),
      optional(seq(':', field('format', alias($.identifier, $.format_specifier)))),
      '}',
    ),

    interpolation_width: $ => seq(optional('-'), $.integer_literal),

    comment: _ => token(seq('//', /[^\n]*/)),
  },
});
