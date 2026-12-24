//! Recursive collection tree and its traversal helpers.

use rune::{TextEdit, Waker};

use crate::state::{KvRow, RequestDraft};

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
            copy.params = draft
                .params
                .iter()
                .map(|row| KvRow::new(row.name.text.as_str(), row.value.text.as_str()))
                .collect();
            copy.body_type = draft.body_type;
            copy.description = TextEdit::new(draft.description.text.as_str());
            copy.tags = draft.tags.clone();
            copy.auth = draft.auth.clone();
            copy.body = TextEdit::new(draft.body.text.as_str());
            copy.script_enabled = draft.script_enabled;
            copy.script = TextEdit::new(draft.script.text.as_str());
            copy.script_output = TextEdit::new(draft.script_output.text.as_str());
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
