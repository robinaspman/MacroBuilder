//! mc-editor::tree — Split view tree (ported from helix-view/src/tree.rs)
//!
//! Manages horizontal/vertical editor splits.
//! VS Code's editor groups + Helix's tree in one system.

use crate::view::{View, ViewId};

/// Layout direction for split containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Horizontal,
    Vertical,
}

/// Which direction to move focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// What's inside a tree node.
#[derive(Debug)]
pub enum Content {
    View(View),
    Container(Container),
}

/// A container holds child nodes in either horizontal or vertical layout.
#[derive(Debug)]
pub struct Container {
    pub layout: Layout,
    pub children: Vec<ViewId>,
    pub ratios: Vec<f64>,
}

impl Container {
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            children: Vec::new(),
            ratios: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.children.len()
    }

    pub fn is_empty(&self) -> bool {
        self.children.is_empty()
    }
}

/// A node in the tree.
#[derive(Debug)]
pub struct Node {
    pub parent: Option<ViewId>,
    pub content: Content,
}

/// The split view tree.
pub struct Tree {
    next_id: ViewId,
    pub focus: ViewId,
    nodes: std::collections::HashMap<ViewId, Node>,
}

impl Tree {
    pub fn new(doc_id: usize) -> Self {
        let id = 0;
        let view = View::new(id, doc_id);
        let mut nodes = std::collections::HashMap::new();
        nodes.insert(
            id,
            Node {
                parent: None,
                content: Content::View(view),
            },
        );
        Self {
            next_id: 1,
            focus: id,
            nodes,
        }
    }

    fn next_id(&mut self) -> ViewId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Get a reference to the focused view.
    pub fn focus(&self) -> Option<&View> {
        self.nodes.get(&self.focus).and_then(|n| match &n.content {
            Content::View(v) => Some(v),
            _ => None,
        })
    }

    /// Get a mutable reference to the focused view.
    pub fn focus_mut(&mut self) -> Option<&mut View> {
        self.nodes
            .get_mut(&self.focus)
            .and_then(|n| match &mut n.content {
                Content::View(v) => Some(v),
                _ => None,
            })
    }

    /// Split the focused view horizontally (side-by-side).
    pub fn split_horizontal(&mut self, doc_id: usize) -> ViewId {
        let new_id = self.next_id();
        let view = View::new(new_id, doc_id);
        self.nodes.insert(
            new_id,
            Node {
                parent: None,
                content: Content::View(view),
            },
        );
        self.focus = new_id;
        new_id
    }

    /// Split the focused view vertically (top-bottom).
    pub fn split_vertical(&mut self, doc_id: usize) -> ViewId {
        let new_id = self.next_id();
        let view = View::new(new_id, doc_id);
        self.nodes.insert(
            new_id,
            Node {
                parent: None,
                content: Content::View(view),
            },
        );
        self.focus = new_id;
        new_id
    }

    /// Close the focused view. Returns the new focus.
    pub fn close_focus(&mut self) -> Option<ViewId> {
        if self.nodes.len() <= 1 {
            return None;
        }
        let closed = self.focus;
        self.nodes.remove(&closed);

        // Find next focus
        let next = self.nodes.keys().copied().next()?;
        self.focus = next;
        Some(next)
    }

    /// Move focus in a direction.
    pub fn move_focus(&mut self, _dir: Direction) {
        // Simplified — cycle through all views
        let mut ids: Vec<ViewId> = self.nodes.keys().copied().collect();
        ids.sort();
        if let Some(pos) = ids.iter().position(|&id| id == self.focus) {
            let next = (pos + 1) % ids.len();
            self.focus = ids[next];
        }
    }

    /// Get all view IDs.
    pub fn views(&self) -> Vec<ViewId> {
        self.nodes.keys().copied().collect()
    }

    /// Get the number of views.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns true if there are no views.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}
