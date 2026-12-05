; Where Zed puts a run button (choices 2557 and 2563): beside `main` at the top of a file, and
; beside the name of each `test`. `@run` is where the button goes; `@sg_test` is the name of the
; test, which a task reads as `$ZED_CUSTOM_sg_test`. The tasks of each tag are in `tasks.json`.
; This file is Zed's alone, not a copy of a query of the grammar.

; `main` at the top of a file, not a method of that name.
((source_file
  (function_declaration
    name: (_) @run @_main
    (#eq? @_main "main")))
  (#set! tag sg-main))

; A test whose name is plain text. One with an escape in it (`\"`) has no button: the text of
; the tree is not the name the test has, which the command would not find. Nor has one with a
; `'`: the tasks hand the name to the shell in single quotes (choice 2574).
((test_declaration
  name: (string_literal
    .
    (string_content) @run @sg_test
    .))
  (#not-match? @sg_test "'")
  (#set! tag sg-test))

; The example of a declaration, `test half` or `test Path.join` (choice 2805): its name is the
; name of the test.
((test_declaration
  name: (example_name) @run @sg_test)
  (#set! tag sg-test))
