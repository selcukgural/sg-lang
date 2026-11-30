; Where a line is indented one step more than the line its construct starts on.

; What stands between a pair of brackets, up to the bracket that closes it.
(_
  "{"
  "}" @end) @indent

(_
  "("
  ")" @end) @indent

(_
  "["
  "]" @end) @indent

; A statement that goes on on the next line: after an operator at the end of a line, and a
; chain of calls written one a line, each starting with its dot.
[
  (variable_declaration)
  (const_declaration)
  (static_declaration)
  (assignment_statement)
  (return_statement)
  (member_expression)
  (call_expression)
  (binary_expression)
  (conditional_expression)
  (coalesce_expression)
] @indent
