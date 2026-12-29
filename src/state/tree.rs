//! Recursive collection tree and its traversal helpers.

use rune::{TextEdit, Waker};

use crate::state::{AuthConfig, EnvVarRow, RequestDraft};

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

#[allow(clippy::large_enum_variant)]
pub enum TreeNode {
    Folder {
        id: u64,
        name: String,
        expanded: bool,
        children: Vec<TreeNode>,
        variables: Vec<EnvVarRow>,
        pre_script: TextEdit,
        test_script: TextEdit,
        auth: AuthConfig,
    },
    Request {
        id: u64,
        name: String,
        draft: Box<RequestDraft>,
    },
}

impl TreeNode {
    pub fn new_folder(id: u64, name: impl Into<String>, expanded: bool) -> Self {
        Self::Folder {
            id,
            name: name.into(),
            expanded,
            children: Vec::new(),
            variables: Vec::new(),
            pre_script: TextEdit::new(""),
            test_script: TextEdit::new(""),
            auth: AuthConfig::default(),
        }
    }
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

#[allow(clippy::result_large_err)]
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
#[allow(clippy::result_large_err)]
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
/// Returns the id of the folder directly containing `id` (at any nesting depth).
pub(crate) fn containing_folder(nodes: &[TreeNode], id: u64) -> Option<u64> {
    for node in nodes {
        if let TreeNode::Folder {
            id: folder_id,
            children,
            ..
        } = node
        {
            if children.iter().any(|child| child.id() == id) {
                return Some(*folder_id);
            }
            if let Some(found) = containing_folder(children, id) {
                return Some(found);
            }
        }
    }
    None
}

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

#[allow(clippy::result_large_err)]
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
            variables,
            pre_script,
            test_script,
            auth,
            ..
        } => TreeNode::Folder {
            id,
            name: format!("{name} copy"),
            expanded: *expanded,
            variables: variables.clone(),
            pre_script: pre_script.clone(),
            test_script: test_script.clone(),
            auth: auth.clone(),
            children: children
                .iter()
                .map(|child| clone_tree_node(child, next_id, waker.clone()))
                .collect(),
        },
        TreeNode::Request { name, draft, .. } => {
            let mut copy = draft.cloned_with_waker(waker);
            copy.name = format!("{name} copy");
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
