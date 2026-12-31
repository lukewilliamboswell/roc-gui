//! Batches that the engine wrote, so that a reading we share with our own
//! encoder can't hide. `engine.roc` says how to write them again.

use roc_gui_wire::batch;
use roc_gui_wire::tree::{Canonical, CanonicalNode, Tree};

fn bytes(hex: &str) -> Vec<u8> {
    if hex == "-" {
        return Vec::new();
    }
    let digits = hex.as_bytes().chunks(2);
    digits
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// A tree without the ids that depend on how it came about.
fn page(tree: &Tree) -> (CanonicalNode, Vec<Vec<usize>>) {
    fn forget(node: &mut CanonicalNode) {
        node.id = None;
        node.children.iter_mut().for_each(forget);
    }
    let Canonical { mut root, refs } = tree.canonical();
    forget(&mut root);
    let mut refs: Vec<_> = refs.into_values().collect();
    refs.sort();
    (root, refs)
}

/// Each turn leads to the page that a mount of the same state makes.
fn replay(text: &str) -> [u64; batch::OPCODES] {
    let mut seen = [0; batch::OPCODES];
    let mut tree = Tree::new();
    let mut name = "";
    for line in text.lines() {
        let words: Vec<_> = line.split(' ').collect();
        match words[..] {
            ["page", page] => {
                name = page;
                tree = Tree::new();
            }
            ["step", step, turn, mount] => {
                let applied = batch::apply(&mut tree, &bytes(turn))
                    .unwrap_or_else(|error| panic!("{name} {step}: {error}"));
                tree.check_invariants()
                    .unwrap_or_else(|error| panic!("{name} {step}: {error}"));
                for (seen, count) in seen.iter_mut().zip(applied.by_opcode) {
                    *seen += count;
                }
                let mut fresh = Tree::new();
                batch::apply(&mut fresh, &bytes(mount))
                    .unwrap_or_else(|error| panic!("{name} {step}, mounted: {error}"));
                assert_eq!(page(&tree), page(&fresh), "{name} {step}");
            }
            _ => panic!("not a line of batches: {line:.40}"),
        }
    }
    seen
}

#[test]
fn turns_of_the_engine_end_in_the_page_that_a_mount_makes() {
    let seen = replay(include_str!("engine.txt"));
    let used = |opcode: usize| seen[opcode] > 0;
    // Rows, holes, moves, removals, clears, parts, listeners and the guard.
    let wanted = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 21, 22, 23, 25];
    let missing: Vec<_> = wanted.into_iter().filter(|&at| !used(at)).collect();
    assert_eq!(missing, [0; 0], "opcodes that no batch uses");
}

/// A longer run of the generator, named by a variable.
#[test]
fn a_longer_run_agrees_too() {
    if let Ok(path) = std::env::var("ROC_GUI_WIRE_BATCHES") {
        replay(&std::fs::read_to_string(path).unwrap());
    }
}
