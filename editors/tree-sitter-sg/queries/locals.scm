; Where a name is declared, how far it is seen, and where it is used: what `tree-sitter
; highlight` and the editors that read `locals.scm` use to tell a variable from the rest.

; A name is seen to the end of what declares it.
[
  (function_declaration)
  (block)
  (for_statement)
  (as_statement)
  (lock_statement)
  (match_arm)
  (select_arm)
] @local.scope

(parameter
  name: (identifier) @local.definition)

(variable_declaration
  name: (identifier) @local.definition)

; `var (q, r) = e`, and `(0, rest)` in a `match`: a name for each item of the tuple.
(tuple_pattern
  (identifier) @local.definition)

(const_declaration
  name: (identifier) @local.definition)

(static_declaration
  name: (identifier) @local.definition)

(for_statement
  variable: (identifier) @local.definition)

(as_statement
  name: (identifier) @local.definition)

(lock_item
  name: (identifier) @local.definition)

(select_arm
  name: (identifier) @local.definition)

; `var other`, and inside the parentheses of a variant a name alone: `Circle(r)`.
(binding_pattern
  name: (identifier) @local.definition)

(pattern_arguments
  (identifier) @local.definition)

(identifier) @local.reference
