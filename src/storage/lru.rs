//! Owner-local recency. Positions survive hash table growth. Moving a
//! hit only rewires neighboring positions, without hashing other keys.
use super::{BATCH, Entry, WriteError, accounting, budget::Table, sieve::Victims};
use std::sync::Arc;

const END: usize = usize::MAX;

pub(super) struct Node {
    key: Arc<[u8]>,
    prev: usize,
    next: usize,
}

pub(super) struct Lru {
    pub(super) nodes: Vec<Node>,
    oldest: usize,
    newest: usize,
}

impl Lru {
    pub(super) fn new() -> Self {
        Self {
            nodes: Vec::new(),
            oldest: END,
            newest: END,
        }
    }

    pub(super) fn bytes(&self) -> usize {
        accounting::layout::<Node>(self.nodes.capacity())
    }

    fn link(&mut self, left: usize, right: usize) {
        if left == END {
            self.oldest = right;
        } else {
            self.nodes[left].next = right;
        }
        if right == END {
            self.newest = left;
        } else {
            self.nodes[right].prev = left;
        }
    }

    fn detach(&mut self, pos: usize) {
        self.link(self.nodes[pos].prev, self.nodes[pos].next);
    }

    fn append(&mut self, pos: usize) {
        self.link(self.newest, pos);
        self.link(pos, END);
    }

    pub(super) fn insert(&mut self, key: Arc<[u8]>) -> u64 {
        let pos = self.nodes.len();
        debug_assert!(pos < self.nodes.capacity());
        self.nodes.push(Node {
            key,
            prev: END,
            next: END,
        });
        self.append(pos);
        pos as u64
    }

    pub(super) fn touch(&mut self, id: u64) {
        let pos = id as usize;
        if self.newest != pos {
            self.detach(pos);
            self.append(pos);
        }
    }

    pub(super) fn remove(&mut self, id: u64, entries: &mut Table) {
        let pos = id as usize;
        self.detach(pos);
        self.nodes.swap_remove(pos);
        // Repair the row and both links of the node moved into the gap.
        if let Some(node) = self.nodes.get(pos) {
            entries.get_mut(&node.key).expect("indexed row").sequence = id;
            let (prev, next) = (node.prev, node.next);
            self.link(prev, pos);
            self.link(pos, next);
        }
    }

    pub(super) fn victims(
        &self,
        entries: &Table,
        protected: &[&[u8]],
        minimum: usize,
        needed: usize,
    ) -> Result<Victims, WriteError> {
        let mut plan = Victims::default();
        let mut pos = self.oldest;
        for _ in 0..BATCH {
            let Some(node) = self.nodes.get(pos) else {
                break;
            };
            pos = node.next;
            if protected.contains(&node.key.as_ref()) {
                continue;
            }
            let row: &Entry = &entries[&node.key];
            plan.keys.push(node.key.clone());
            // Removing a row retains the vector's backing allocation.
            plan.bytes += row.removable_bytes(node.key.len());
            if plan.keys.len() >= minimum && plan.bytes >= needed {
                return Ok(plan);
            }
        }
        Err(WriteError::OutOfMemory)
    }
}

#[cfg(test)]
mod tests;
