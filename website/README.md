# The web site of SG

[sg-lang.org](https://sg-lang.org) is built from this folder by [`plain/`](plain/README.md) (choice 2081): plain
pages made from Markdown by one script, with a page for each word of the language, its manual page, and the
wildcat logo. How to build and check it is in [`plain/README.md`](plain/README.md).

- `docs/` holds the pages: `learn/` (install, the tour, the book), `reference/` and `library/`, `about/` (why SG,
  its history, the repository, and the community: the mailing list, Discussions and where each kind of question
  goes) and `status.md`. `learn/for-rust.md` is made from `design/06-rust-to-sg.md`, and `benchmarks/` from the
  repository's `benchmarks/`, by `scripts/sync-docs.mjs` before every build: change those files, not the copies.
- `words/` holds one page for each word, sign, type and command that has a page of its own.
- Every ```` ```sg ```` block on a page of `docs/` is a whole program, and `scripts/check-examples.mjs` runs it
  with `sg` (`npm run check` in `plain/` runs it first): the ```` ```text ```` block after it is what it prints.
  ```` ```sg error ```` must be refused, and ```` ```sg test ```` runs its tests. The program in the repository's
  root README is held to the same rules. A slice that changes what a page shows changes the page in the same
  commit.

The Docusaurus site that published sg-lang.org until 27 November 2026 (choices
[1383-1390](../design/decisions/2026-11-19.md#slice-121)) was taken out of the repository on 28 November 2026
(choice [2263](../design/decisions/2026-11-28.md#docusaurus-taken-out)); the history keeps it.
