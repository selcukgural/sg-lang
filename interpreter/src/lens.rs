//! What the editor shows above a line and runs when it is clicked (`textDocument/codeLens`,
//! choices 2552-2556): "▶ Run" above `main`, "▶ Run test" above each `test` and "▶ Run all
//! tests" above the first test of a file, which run the program or its tests in a terminal of
//! the editor; and "N references" above each declaration of the top of a file and each method,
//! which shows where its name is written.
//!
//! Only what a check found is shown. A file of a package, or of the language's own module,
//! has no run or test of its own to run, and shows only the references. The places are counted
//! in a check that found nothing wrong: one that did may have stopped a body before a name
//! (choice 2562).

use std::collections::{HashMap, HashSet};

use crate::diag::Span;
use crate::index::{Index, Origin, SymbolKind, Target};

/// What a lens does when it is clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Runs the program: `sg <program>`.
    Run,
    /// Runs the tests of the program, or only those of a name: `sg test <program> --only name`.
    Test(Option<String>),
    /// Shows the places of the name the lens is above, which are this many, its declaration left
    /// out.
    References(usize),
}

/// A lens of a file: above the name written at `name` (in its file, as it was checked).
#[derive(Clone, Debug, PartialEq)]
pub struct Lens {
    pub name: Span,
    pub action: Action,
}

impl Lens {
    /// What the editor shows of it.
    pub fn title(&self) -> String {
        match &self.action {
            Action::Run => "▶ Run".to_string(),
            Action::Test(Some(_)) => "▶ Run test".to_string(),
            Action::Test(None) => "▶ Run all tests".to_string(),
            Action::References(1) => "1 reference".to_string(),
            Action::References(count) => format!("{count} references"),
        }
    }
}

/// How many places each symbol is written in, by its number, its declaration left out: across
/// every file the check read.
fn counted(index: &Index) -> HashMap<usize, usize> {
    let mut counts = HashMap::new();
    for (file, known) in index.files.iter().enumerate() {
        for each in &known.refs {
            let Target::Symbol(id) = each.target else { continue };
            let symbol = &index.symbols[id];
            if each.declares || (symbol.file == file && symbol.name_span == each.span) {
                continue;
            }
            *counts.entry(id).or_insert(0) += 1;
        }
    }
    counts
}

/// The lenses of a file that run the program or its tests, in the order they are written.
pub fn runs(index: &Index, file: usize) -> Vec<Lens> {
    let Some(known) = index.files.get(file).filter(|known| known.origin == Origin::Program) else { return Vec::new() };
    let mut lenses = Vec::new();
    // `main` is the function of the root that has that name.
    let main = known.outline.iter().map(|id| &index.symbols[*id]).find(|symbol| symbol.kind == SymbolKind::Function && symbol.full == "main" && !symbol.c_name);
    if let Some(main) = main {
        lenses.push(Lens { name: main.name_span, action: Action::Run });
    }
    for (number, test) in known.tests.iter().enumerate() {
        if number == 0 {
            lenses.push(Lens { name: test.name_span, action: Action::Test(None) });
        }
        lenses.push(Lens { name: test.name_span, action: Action::Test(Some(test.name.clone())) });
    }
    lenses
}

/// The lenses of a file that count the places of names, in the order they are written: of each
/// declaration of the top of the file but `main`, which is run and called by nothing, and of
/// each method of its types.
pub fn references(index: &Index, file: usize) -> Vec<Lens> {
    let Some(known) = index.files.get(file) else { return Vec::new() };
    let counts = counted(index);
    let lens = |id: usize, symbol: &crate::index::Symbol| Lens { name: symbol.name_span, action: Action::References(counts.get(&id).copied().unwrap_or(0)) };
    let kinds = [SymbolKind::Function, SymbolKind::Struct, SymbolKind::Enum, SymbolKind::Interface, SymbolKind::Alias, SymbolKind::Const, SymbolKind::Static, SymbolKind::CVariable];
    let mut lenses: Vec<Lens> = known.outline.iter().map(|id| (*id, &index.symbols[*id])).filter(|(_, symbol)| kinds.contains(&symbol.kind) && !(symbol.kind == SymbolKind::Function && symbol.full == "main")).map(|(id, symbol)| lens(id, symbol)).collect();
    let outlined: HashSet<usize> = known.outline.iter().copied().collect();
    for (id, symbol) in index.symbols.iter().enumerate() {
        if symbol.kind == SymbolKind::Method && symbol.file == file && symbol.container.is_some_and(|owner| outlined.contains(&owner)) {
            lenses.push(lens(id, symbol));
        }
    }
    lenses.sort_by_key(|lens| lens.name.start);
    lenses
}
