//! What the host keeps for a `gui-list`: which rows it has, how tall they
//! were, and where the list is scrolled to.

use crate::frame::Reach;
use crate::vocabulary;
use gpui::{ListAlignment, ListOffset, ListState, Pixels, px};
use roc_gui_wire::tree::{Key, Tree};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

/// How far beyond its edges a list draws rows.
const OVERDRAW: Pixels = px(120.);

/// Where a list was told to go, until it is there. The way to a row that has
/// not been measured is a guess.
#[derive(Clone, Copy, PartialEq)]
enum Goal {
    Row(usize),
    End,
}

/// How often a list corrects its way to a goal.
const TRIES: u8 = 4;

pub struct List {
    pub state: ListState,
    /// The rows that the program has given, from `start` on.
    pub rows: Rc<Vec<Key>>,
    pub start: usize,
    pub count: usize,
    index: HashMap<Key, usize>,
    reveal: Option<String>,
    /// The rows drawn last time, as a first index and an end.
    pub seen: Rc<Cell<(usize, usize)>>,
    /// Those rows. Another order can put others at the same indices.
    pub drawn: Vec<Key>,
    /// The page that the program was asked for last.
    asked: Option<(usize, usize)>,
    goal: Option<(Goal, u8)>,
}

fn number(tree: &Tree, key: Key, name: &str) -> Option<usize> {
    tree.node(key).attr(name)?.parse().ok()
}

impl List {
    pub fn new(tree: &Tree, key: Key) -> Self {
        let height = number(tree, key, "row-height").unwrap_or(28).max(1);
        let mut list = Self {
            state: ListState::new(0, ListAlignment::Top, OVERDRAW)
                .with_uniform_item_height(px(height as f32)),
            rows: Rc::default(),
            start: 0,
            count: 0,
            index: HashMap::new(),
            reveal: None,
            seen: Rc::default(),
            drawn: Vec::new(),
            asked: None,
            goal: None,
        };
        list.update(tree, key);
        list
    }

    /// The row at `index`, if the program has given it.
    pub fn row(&self, index: usize) -> Option<Key> {
        self.rows.get(index.checked_sub(self.start)?).copied()
    }

    pub fn index_of(&self, row: Key) -> Option<usize> {
        self.index.get(&row).map(|at| at + self.start)
    }

    /// Take in the rows that the program gives now. The row at the top stays
    /// where it is while rows above it come and go, unless the list is at its
    /// very start.
    pub fn update(&mut self, tree: &Tree, key: Key) {
        let rows = vocabulary::elements(tree, key).collect::<Vec<_>>();
        let start = number(tree, key, "start").unwrap_or(0);
        let count = number(tree, key, "count").unwrap_or(start + rows.len());
        if *self.rows != rows || self.start != start || self.count != count {
            let top = self.state.logical_scroll_top();
            let at_start = top.item_ix == 0 && top.offset_in_item <= px(0.);
            let anchor = self.row(top.item_ix).filter(|_| !at_start);
            let old = self.rows.clone();
            let (from, to, fresh) = self.differ(&rows, start, count);
            if from < to || fresh > 0 {
                self.state.splice(from..to, fresh);
            }
            self.index = rows
                .iter()
                .enumerate()
                .map(|(at, &row)| (row, at))
                .collect();
            self.rows = Rc::new(rows);
            self.start = start;
            self.count = count;
            self.asked = None;
            if let Some(index) = anchor.and_then(|row| self.index_of(row)) {
                self.state.scroll_to(ListOffset {
                    item_ix: index,
                    offset_in_item: top.offset_in_item,
                });
            } else if at_start || !old.iter().any(|row| self.index.contains_key(row)) {
                // These are other rows, of which none says how far the list
                // moved.
                self.state.scroll_to(ListOffset {
                    item_ix: top.item_ix.min(count.saturating_sub(1)),
                    offset_in_item: px(0.),
                });
            }
        }
        let reveal = tree.node(key).attr("reveal").map(str::to_owned);
        if reveal != self.reveal {
            if let Some(index) = reveal.as_deref().and_then(|word| word.parse().ok()) {
                self.reveal_row(index);
            }
            self.reveal = reveal;
        }
    }

    /// The smallest stretch of the old list that has to be replaced, and how
    /// many rows replace it. A row that the program had not given, or no
    /// longer gives, counts as unchanged, so the height it had is kept.
    fn differ(&self, rows: &[Key], start: usize, count: usize) -> (usize, usize, usize) {
        let now = |index: usize| {
            index
                .checked_sub(start)
                .and_then(|at| rows.get(at))
                .copied()
        };
        let same = |old: usize, new: usize| match (self.row(old), now(new)) {
            (Some(old), Some(new)) => old == new,
            _ => true,
        };
        let least = self.count.min(count);
        // Match the rows that both have, which says how far the list moved.
        let tail = (0..least)
            .take_while(|back| same(self.count - 1 - back, count - 1 - back))
            .count();
        let head = (0..least - tail).take_while(|&at| same(at, at)).count();
        (head, self.count - tail, count - tail - head)
    }

    pub fn reveal_row(&mut self, index: usize) {
        let index = index.min(self.count.saturating_sub(1));
        self.goal = Some((Goal::Row(index), 0));
        self.approach(index);
    }

    fn approach(&self, index: usize) {
        if self.state.viewport_bounds().size.height > px(0.) {
            self.state.scroll_to_reveal_item(index);
        } else {
            // Nothing has been laid out yet.
            self.state.scroll_to(ListOffset {
                item_ix: index,
                offset_in_item: px(0.),
            });
        }
    }

    pub fn go_to_end(&mut self) {
        self.goal = Some((Goal::End, 0));
        self.state.scroll_to_end();
    }

    pub fn scroll_by(&mut self, distance: Pixels) {
        self.state.scroll_by(distance);
        self.moved();
    }

    /// A person scrolled. Who comes to the end stays there, also when the rows
    /// at the end turn out taller than the guess. Answers whether they did.
    pub fn moved(&mut self) -> bool {
        self.goal = None;
        let reach = Self::reach(&self.state);
        let ended = reach.most > px(0.) && reach.offset >= reach.most - px(0.5);
        if ended {
            self.go_to_end();
        }
        ended
    }

    /// Whether the list is still on its way to a row.
    pub fn moving(&self) -> bool {
        self.goal.is_some()
    }

    /// Correct the way to the goal, once the rows are laid out. Answers
    /// whether the list has to be drawn again.
    pub fn correct(&mut self) -> bool {
        let Some((goal, tries)) = self.goal else {
            return false;
        };
        let (index, there) = match goal {
            Goal::Row(index) => {
                let view = self.state.viewport_bounds();
                let there = self.state.bounds_for_item(index).is_some_and(|row| {
                    let fits = row.size.height <= view.size.height;
                    let slack = px(0.5);
                    row.top() >= view.top() - slack
                        && (!fits || row.bottom() <= view.bottom() + slack)
                });
                (index, there)
            }
            // The end is laid out from below, so it is no guess.
            Goal::End => (self.count.saturating_sub(1), tries > 0),
        };
        // The program may still have to give the row.
        if self.row(index).is_none() && index < self.count {
            return false;
        }
        if there || tries >= TRIES {
            self.goal = None;
            return false;
        }
        self.goal = Some((goal, tries + 1));
        match goal {
            Goal::Row(index) => self.approach(index),
            Goal::End => self.state.scroll_to_end(),
        }
        true
    }

    pub fn reach(state: &ListState) -> Reach {
        Reach {
            offset: -state.scroll_px_offset_for_scrollbar().y,
            most: state.max_offset_for_scrollbar().y,
            view: state.viewport_bounds().size.height,
        }
    }

    /// The page to ask the program for, when rows are missing in sight or
    /// half a screen beyond.
    pub fn wanted(&mut self) -> Option<(usize, usize)> {
        let (first, end) = self.seen.get();
        let end = end.min(self.count);
        if first >= end {
            return None;
        }
        let ahead = (end - first) / 2;
        let given = self.start..self.start + self.rows.len();
        if first.saturating_sub(ahead) >= given.start && (end + ahead).min(self.count) <= given.end
        {
            return None;
        }
        // A page on either side, in steps, so that a small scroll asks for
        // nothing new. Few rows in sight are tall ones, which cost more.
        let step = if end - first < 10 { 4 } else { 20 };
        let room = (end - first).max(step);
        let start = first.saturating_sub(room) / step * step;
        // One step more covers what the start was rounded by, so that a page
        // is as long everywhere.
        let long = (end - first + room * 2).div_ceil(step) * step + step;
        let stop = (start + long).min(self.count);
        let page = (start, stop - start);
        if self.asked == Some(page) {
            return None;
        }
        self.asked = Some(page);
        Some(page)
    }
}
