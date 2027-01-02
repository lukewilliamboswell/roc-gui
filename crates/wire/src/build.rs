//! Build wire command batches by name in tests, instead of by byte.

use crate::reader::{Reader, put_str};
use crate::tree::Tree;

/// A batch of engine view commands, encoded as `Tree::command` reads them.
#[derive(Clone, Default)]
pub struct Commands(Vec<u8>);

/// The value an instantiated row gives one of its template's holes, in
/// hole order. `Event` holes take no value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoleValue {
    Text(String),
    Attr(Option<String>),
    Id(u32),
    Ref(u32),
    Prop(String),
    Event,
}

/// A template node, encoded as opcode 7 carries it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateNode {
    Element {
        tag: String,
        attrs: Vec<(String, String)>,
        children: Vec<TemplateNode>,
    },
    Text(String),
    Comment(String),
}

/// A template hole, which a row fills at instantiation and opcodes
/// 2, 3 and 22 update later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoleSpec {
    Text,
    Attr(String),
    Event {
        handler: u8,
        name: String,
        kind: u8,
        policies: u32,
    },
    Id,
    Ref,
    /// A property id, as opcode 21 takes it.
    Prop(u8),
}

/// A row template: a node tree plus holes addressed by child-index paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateSpec {
    pub root: TemplateNode,
    pub holes: Vec<(HoleSpec, Vec<u8>)>,
}

fn name_bytes(out: &mut Vec<u8>, value: &str) {
    out.push(0);
    put_str(out, "");
    put_str(out, value);
}

impl TemplateSpec {
    pub fn encode(&self) -> Vec<u8> {
        fn write(out: &mut Vec<u8>, node: &TemplateNode) {
            match node {
                TemplateNode::Element {
                    tag,
                    attrs,
                    children,
                } => {
                    out.push(1);
                    name_bytes(out, tag);
                    out.push(0); // Child container.
                    out.push(attrs.len() as u8);
                    for (name, value) in attrs {
                        name_bytes(out, name);
                        put_str(out, value);
                    }
                    out.push(children.len() as u8);
                    for child in children {
                        write(out, child);
                    }
                }
                TemplateNode::Text(text) => {
                    out.push(2);
                    put_str(out, text);
                }
                TemplateNode::Comment(text) => {
                    out.push(3);
                    put_str(out, text);
                }
            }
        }
        let mut out = Vec::new();
        write(&mut out, &self.root);
        out.push(self.holes.len() as u8);
        for (hole, path) in &self.holes {
            out.push(match hole {
                HoleSpec::Text => 1,
                HoleSpec::Attr(_) => 2,
                HoleSpec::Event { .. } => 3,
                HoleSpec::Id => 4,
                HoleSpec::Ref => 5,
                HoleSpec::Prop(_) => 6,
            });
            out.push(path.len() as u8);
            for &index in path {
                out.extend_from_slice(&[0, index]);
            }
            match hole {
                HoleSpec::Attr(name) => name_bytes(&mut out, name),
                HoleSpec::Event {
                    handler,
                    name,
                    kind,
                    policies,
                } => {
                    out.push(*handler);
                    put_str(&mut out, name);
                    out.push(*kind);
                    out.extend_from_slice(&policies.to_le_bytes());
                }
                HoleSpec::Prop(id) => out.push(*id),
                HoleSpec::Text | HoleSpec::Id | HoleSpec::Ref => {}
            }
        }
        out
    }
}

impl Commands {
    pub fn new() -> Self {
        Self::default()
    }

    fn op(&mut self, code: u8, words: &[u32]) -> &mut Self {
        self.0.push(code);
        for word in words {
            self.0.extend_from_slice(&word.to_le_bytes());
        }
        self
    }

    fn name(&mut self, value: &str) -> &mut Self {
        self.0.push(0);
        put_str(&mut self.0, "");
        put_str(&mut self.0, value);
        self
    }

    /// Opcode 8: an element `tag` under `parent`, before `before` (0 appends).
    pub fn element(&mut self, id: u32, parent: u32, before: u32, tag: &str) -> &mut Self {
        self.op(8, &[id, parent, before]).name(tag);
        self.0.push(0);
        self
    }

    /// Opcode 10: a text node.
    pub fn text(&mut self, id: u32, parent: u32, before: u32, text: &str) -> &mut Self {
        self.op(10, &[id, parent, before]);
        put_str(&mut self.0, text);
        self
    }

    /// Opcode 9: set or, with `None`, remove an attribute.
    pub fn attr(&mut self, id: u32, name: &str, value: Option<&str>) -> &mut Self {
        self.op(9, &[id]).name(name);
        match value {
            Some(value) => {
                self.0.push(1);
                put_str(&mut self.0, value);
            }
            None => self.0.push(0),
        }
        self
    }

    /// Opcode 11: listen for `event` with `handler`.
    pub fn listen(&mut self, id: u32, handler: u32, event: &str) -> &mut Self {
        self.listen_with(id, handler, event, 1, 0)
    }

    /// Opcode 11: listen for `event` with explicit wire `kind` and `policies`.
    pub fn listen_with(
        &mut self,
        id: u32,
        handler: u32,
        event: &str,
        kind: u8,
        policies: u32,
    ) -> &mut Self {
        self.op(11, &[id, handler]);
        put_str(&mut self.0, event);
        self.0.push(kind);
        self.0.extend_from_slice(&policies.to_le_bytes());
        self
    }

    /// Opcode 12: replace the text of a text node.
    pub fn set_text(&mut self, id: u32, text: &str) -> &mut Self {
        self.op(12, &[id]);
        put_str(&mut self.0, text);
        self
    }

    /// Opcode 26: a comment node.
    pub fn comment(&mut self, id: u32, parent: u32, before: u32, text: &str) -> &mut Self {
        self.op(26, &[id, parent, before]);
        put_str(&mut self.0, text);
        self
    }

    /// Opcode 21: set a property (1 value, 2 checked, 3 pointer-zone,
    /// 4 keymap-down, 5 keymap-up).
    pub fn prop(&mut self, id: u32, prop: u8, value: &str) -> &mut Self {
        self.op(21, &[id]);
        self.0.push(prop);
        put_str(&mut self.0, value);
        self
    }

    /// Opcode 7: register an encoded template (see `Template::decode`).
    pub fn template(&mut self, id: u32, encoded: &[u8]) -> &mut Self {
        self.op(7, &[id, encoded.len() as u32]);
        self.0.extend_from_slice(encoded);
        self
    }

    /// Opcode 1: clone template `template` as row `id`, filling its holes.
    pub fn instantiate(
        &mut self,
        id: u32,
        parent: u32,
        before: u32,
        template: u32,
        holes: &[HoleValue],
    ) -> &mut Self {
        self.op(1, &[id, parent, before, template]);
        for hole in holes {
            match hole {
                HoleValue::Text(text) | HoleValue::Prop(text) => put_str(&mut self.0, text),
                HoleValue::Attr(None) => self.0.push(0),
                HoleValue::Attr(Some(value)) => {
                    self.0.push(1);
                    put_str(&mut self.0, value);
                }
                HoleValue::Id(word) | HoleValue::Ref(word) => {
                    self.0.extend_from_slice(&word.to_le_bytes())
                }
                HoleValue::Event => {}
            }
        }
        self
    }

    /// Opcode 2: set the text hole `hole` of row `row`.
    pub fn hole_text(&mut self, row: u32, hole: u8, text: &str) -> &mut Self {
        self.op(2, &[row]);
        self.0.push(hole);
        put_str(&mut self.0, text);
        self
    }

    /// Opcode 3: set or remove the attribute hole `hole` of row `row`.
    pub fn hole_attr(&mut self, row: u32, hole: u8, value: Option<&str>) -> &mut Self {
        self.op(3, &[row]);
        self.0.push(hole);
        match value {
            Some(value) => {
                self.0.push(1);
                put_str(&mut self.0, value);
            }
            None => self.0.push(0),
        }
        self
    }

    /// Opcode 22: set the property hole `hole` of row `row`.
    pub fn hole_prop(&mut self, row: u32, hole: u8, value: &str) -> &mut Self {
        self.op(22, &[row]);
        self.0.push(hole);
        put_str(&mut self.0, value);
        self
    }

    /// Opcode 4: move `id` before `before` (0 moves it last).
    pub fn move_before(&mut self, id: u32, before: u32) -> &mut Self {
        self.op(4, &[id, before])
    }

    /// Opcode 5: remove a node and its subtree.
    pub fn remove(&mut self, id: u32) -> &mut Self {
        self.op(5, &[id])
    }

    /// Opcode 6: remove every child of `id`.
    pub fn clear(&mut self, id: u32) -> &mut Self {
        self.op(6, &[id, 0])
    }

    /// Opcode 38: stop listening for `event`.
    pub fn unlisten(&mut self, id: u32, event: &str) -> &mut Self {
        self.op(38, &[id]);
        put_str(&mut self.0, event);
        self
    }

    /// Opcode 18: ask something of one element (1 focus, 2 blur, 3 focus and
    /// select the text, 4 apply the value, 5 focus without scrolling).
    pub fn refer(&mut self, op: u8, id: u32) -> &mut Self {
        self.0.extend([18, op]);
        self.0.extend_from_slice(&id.to_le_bytes());
        self
    }

    /// Append another batch's commands.
    pub fn extend(&mut self, other: &Commands) -> &mut Self {
        self.0.extend_from_slice(&other.0);
        self
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn apply(&self, tree: &mut Tree) -> crate::Result<()> {
        let mut reader = Reader::new(&self.0);
        while !reader.done() {
            let opcode = reader.u8()?;
            if !tree.command(opcode, &mut reader)? {
                return Err(format!("opcode {opcode} is not a view command"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_edits_a_tree_by_id() {
        let mut tree = Tree::new();
        Commands::new()
            .element(1, 0, 0, "ui-vstack")
            .element(2, 1, 0, "ui-button")
            .text(3, 2, 0, "Save")
            .element(4, 1, 2, "ui-text")
            .attr(2, "enabled", Some("false"))
            .listen(2, 7, "click")
            .apply(&mut tree)
            .unwrap();
        let key = |tree: &Tree, id| tree.key(id).unwrap();
        let button = key(&tree, 2);
        assert_eq!(tree.node(key(&tree, 1)).children, [key(&tree, 4), button]);
        assert_eq!(tree.caption(button), "Save");
        assert_eq!(tree.node(button).attr("enabled"), Some("false"));
        assert!(tree.node(button).listens("click"));

        Commands::new()
            .set_text(3, "Saved")
            .attr(2, "enabled", None)
            .move_before(2, 4)
            .remove(4)
            .apply(&mut tree)
            .unwrap();
        assert_eq!(tree.caption(button), "Saved");
        assert_eq!(tree.node(button).attr("enabled"), None);
        assert_eq!(tree.key(4), None);
        Commands::new().clear(1).apply(&mut tree).unwrap();
        assert!(tree.node(key(&tree, 1)).children.is_empty());
    }
}
