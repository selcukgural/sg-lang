; The outline of a file, in the form Zed reads: `@item` is what an entry stands for, `@name`
; its name, and `@context` the words shown beside the name.

(comment) @annotation

; Functions at the top of a file, and the methods of a struct or an enum.
(function_declaration
  "public"? @context
  "export"? @context
  "async"? @context
  return_type: (_) @context
  name: (_) @name) @item

(struct_declaration
  "public"? @context
  "struct" @context
  name: (_) @name) @item

(union_declaration
  "public"? @context
  "union" @context
  name: (_) @name) @item

(enum_declaration
  "public"? @context
  "flags"? @context
  "enum" @context
  name: (_) @name) @item

(interface_declaration
  "public"? @context
  "interface" @context
  name: (_) @name) @item

(enum_variant
  name: (_) @name) @item

(field_declaration
  "public"? @context
  type: (_) @context
  name: (_) @name) @item

(alias_declaration
  "public"? @context
  "alias" @context
  name: (_) @name) @item

(distinct_declaration
  "public"? @context
  "distinct" @context
  name: (_) @name) @item

; Consts and statics of the file; those of a block are not part of its outline.
(source_file
  (const_declaration
    "public"? @context
    "const" @context
    type: (_) @context
    name: (_) @name) @item)

(source_file
  (static_declaration
    "public"? @context
    "static" @context
    "locked"? @context
    type: (_) @context
    name: (_) @name) @item)

(test_declaration
  "test" @context
  name: (_) @name) @item

; The functions, variables and types of C that an `extern` block declares, and the methods an
; interface declares.
(function_signature
  "public"? @context
  return_type: (_) @context
  name: (_) @name) @item

(extern_variable_declaration
  "public"? @context
  type: (_) @context
  name: (_) @name) @item

(extern_struct_declaration
  "public"? @context
  "struct" @context
  name: (_) @name) @item
