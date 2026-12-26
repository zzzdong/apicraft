//! Recursive collection tree and its traversal helpers.

use anomaly_rune_ui::PickerState;
use rune::{TextEdit, Waker};

use crate::state::{KvRow, RequestDraft};

/// Drag payload carried between collection tree items during drag-and-drop reordering.
#[derive(Clone, Debug)]
pub enum DragItem {
    Request(u64),
    Folder(u64),
}

/// Drop target for a dragged collection tree item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragTarget {
    /// Drop onto a folder: move the item into that folder.
    IntoFolder(u64),
    /// Drop before a sibling: move to the same parent, just before that sibling.
    Before(u64),
    /// Drop on the empty tree area: move to the root level.
    Root,
}

pub enum TreeNode {
    Folder {
        id: u64,
        name: String,
        expanded: bool,
        children: Vec<TreeNode>,
    },
    Request {
        id: u64,
        name: String,
        draft: Box<RequestDraft>,
    },
}

impl TreeNode {
    pub fn id(&self) -> u64 {
        match self {
            Self::Folder { id, .. } | Self::Request { id, .. } => *id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Folder { name, .. } | Self::Request { name, .. } => name,
        }
    }

    pub fn is_folder(&self) -> bool {
        matches!(self, Self::Folder { .. })
    }
}

pub(crate) fn find_node(nodes: &[TreeNode], id: u64) -> Option<&TreeNode> {
    for node in nodes {
        if node.id() == id {
            return Some(node);
        }
        if let TreeNode::Folder { children, .. } = node
            && let Some(found) = find_node(children, id)
        {
            return Some(found);
        }
    }
    None
}

pub(crate) fn find_node_mut(nodes: &mut [TreeNode], id: u64) -> Option<&mut TreeNode> {
    for node in nodes {
        if node.id() == id {
            return Some(node);
        }
        if let TreeNode::Folder { children, .. } = node
            && let Some(found) = find_node_mut(children, id)
        {
            return Some(found);
        }
    }
    None
}

pub(crate) fn find_draft(nodes: &[TreeNode], id: u64) -> Option<&RequestDraft> {
    match find_node(nodes, id)? {
        TreeNode::Request { draft, .. } => Some(draft.as_ref()),
        TreeNode::Folder { .. } => None,
    }
}

pub(crate) fn find_draft_mut(nodes: &mut [TreeNode], id: u64) -> Option<&mut RequestDraft> {
    match find_node_mut(nodes, id)? {
        TreeNode::Request { draft, .. } => Some(draft.as_mut()),
        TreeNode::Folder { .. } => None,
    }
}

pub(crate) fn insert_node(
    nodes: &mut Vec<TreeNode>,
    parent: Option<u64>,
    mut node: TreeNode,
) -> Result<(), TreeNode> {
    match parent {
        None => {
            nodes.push(node);
            Ok(())
        }
        Some(parent) => {
            for existing in nodes.iter_mut() {
                if let TreeNode::Folder {
                    id,
                    children,
                    expanded,
                    ..
                } = existing
                {
                    if *id == parent {
                        *expanded = true;
                        children.push(node);
                        return Ok(());
                    }
                    match insert_node(children, Some(parent), node) {
                        Ok(()) => return Ok(()),
                        Err(returned) => node = returned,
                    }
                }
            }
            Err(node)
        }
    }
}

/// Inserts `node` immediately before the node with `target` id, at the same nesting level.
pub(crate) fn insert_node_before(
    nodes: &mut Vec<TreeNode>,
    target: u64,
    mut node: TreeNode,
) -> Result<(), TreeNode> {
    for index in 0..nodes.len() {
        if nodes[index].id() == target {
            nodes.insert(index, node);
            return Ok(());
        }
        if let TreeNode::Folder { children, .. } = &mut nodes[index] {
            match insert_node_before(children, target, node) {
                Ok(()) => return Ok(()),
                Err(returned) => node = returned,
            }
        }
    }
    Err(node)
}

/// Returns true when `descendant` is nested inside the folder `ancestor` (directly or transitively).
pub(crate) fn is_descendant(nodes: &[TreeNode], ancestor: u64, descendant: u64) -> bool {
    let Some(TreeNode::Folder { children, .. }) = find_node(nodes, ancestor) else {
        return false;
    };
    find_node(children, descendant).is_some()
}

pub(crate) fn remove_node(nodes: &mut Vec<TreeNode>, id: u64) -> Option<TreeNode> {
    for index in 0..nodes.len() {
        if nodes[index].id() == id {
            return Some(nodes.remove(index));
        }
        if let TreeNode::Folder { children, .. } = &mut nodes[index]
            && let Some(found) = remove_node(children, id)
        {
            return Some(found);
        }
    }
    None
}

pub(crate) fn collect_request_ids(node: &TreeNode, out: &mut Vec<u64>) {
    match node {
        TreeNode::Request { id, .. } => out.push(*id),
        TreeNode::Folder { children, .. } => {
            for child in children {
                collect_request_ids(child, out);
            }
        }
    }
}

pub(crate) fn first_request_id(nodes: &[TreeNode]) -> Option<u64> {
    for node in nodes {
        match node {
            TreeNode::Request { id, .. } => return Some(*id),
            TreeNode::Folder { children, .. } => {
                if let Some(id) = first_request_id(children) {
                    return Some(id);
                }
            }
        }
    }
    None
}

pub(crate) fn insert_after(
    nodes: &mut Vec<TreeNode>,
    target: u64,
    mut node: TreeNode,
) -> Result<(), TreeNode> {
    for index in 0..nodes.len() {
        if nodes[index].id() == target {
            nodes.insert(index + 1, node);
            return Ok(());
        }
        if let TreeNode::Folder { children, .. } = &mut nodes[index] {
            match insert_after(children, target, node) {
                Ok(()) => return Ok(()),
                Err(returned) => node = returned,
            }
        }
    }
    Err(node)
}

pub(crate) fn clone_tree_node(
    node: &TreeNode,
    next_id: &mut u64,
    waker: Option<Waker>,
) -> TreeNode {
    let id = *next_id;
    *next_id += 1;
    match node {
        TreeNode::Folder {
            name,
            expanded,
            children,
            ..
        } => TreeNode::Folder {
            id,
            name: format!("{name} copy"),
            expanded: *expanded,
            children: children
                .iter()
                .map(|child| clone_tree_node(child, next_id, waker.clone()))
                .collect(),
        },
        TreeNode::Request { name, draft, .. } => {
            let mut copy = RequestDraft::new(format!("{} copy", name), waker);
            copy.method = draft.method;
            copy.url = TextEdit::new(draft.url.text.as_str());
            copy.active_tab = draft.active_tab;
            copy.headers = draft
                .headers
                .iter()
                .map(|row| KvRow::new(row.name.text.as_str(), row.value.text.as_str()))
                .collect();
            copy.query_params = draft
                .query_params
                .iter()
                .map(|row| KvRow::new(row.name.text.as_str(), row.value.text.as_str()))
                .collect();
            copy.params = draft.params.clone();
            copy.body_type = draft.body_type;
            copy.description = TextEdit::new(draft.description.text.as_str());
            copy.tags = draft.tags.clone();
            copy.auth = draft.auth.clone();
            copy.body = TextEdit::new(draft.body.text.as_str());
            copy.script_enabled = draft.script_enabled;
            copy.script = TextEdit::new(draft.script.text.as_str());
            copy.script_output = TextEdit::new(draft.script_output.text.as_str());
            copy.tests_enabled = draft.tests_enabled;
            copy.tests = TextEdit::new(draft.tests.text.as_str());
            copy.response_variables = draft.response_variables.clone();
            copy.variable_pickers = (0..copy.response_variables.len())
                .map(|_| PickerState::new())
                .collect();
            TreeNode::Request {
                id,
                name: format!("{name} copy"),
                draft: Box::new(copy),
            }
        }
    }
}

pub(crate) fn for_each_draft_mut(nodes: &mut [TreeNode], f: &mut impl FnMut(&mut RequestDraft)) {
    for node in nodes {
        match node {
            TreeNode::Request { draft, .. } => f(draft.as_mut()),
            TreeNode::Folder { children, .. } => for_each_draft_mut(children, f),
        }
    }
}
