//! A map with a byte budget that lets the least recently used entries go
//! first, for the glyph caches. Every get and insert is O(1): the entries
//! sit on a list from newest to oldest, so the oldest is always at hand
//! and no insert scans the map.

use std::collections::HashMap;
use std::hash::Hash;

/// No entry: the end of the list.
const NIL: usize = usize::MAX;

struct Node<K, V> {
    key: K,
    value: V,
    bytes: usize,
    newer: usize,
    older: usize,
}

pub struct Lru<K, V> {
    /// Each key's place in `nodes`.
    map: HashMap<K, usize>,
    nodes: Vec<Option<Node<K, V>>>,
    /// Places in `nodes` an eviction left empty.
    free: Vec<usize>,
    newest: usize,
    oldest: usize,
    /// The entries' own bytes, as their inserts gave them.
    entries: usize,
    budget: usize,
}

/// The bytes a `HashMap` with `capacity` keeps for its table, as hashbrown
/// allocates it: one slot of `slot` bytes and one control byte per bucket,
/// plus one 16-byte group. Buckets are a power of two with an eighth kept
/// free (4 or 8 for tiny tables).
pub fn table_bytes(capacity: usize, slot: usize) -> usize {
    if capacity == 0 {
        return 0;
    }
    let buckets = match capacity {
        0..=3 => 4,
        4..=7 => 8,
        _ => (capacity * 8).div_ceil(7).next_power_of_two(),
    };
    buckets * slot + buckets + 16
}

impl<K: Hash + Eq + Clone, V> Lru<K, V> {
    /// An empty map whose entries may take `budget` bytes.
    pub fn new(budget: usize) -> Self {
        Lru { map: HashMap::new(), nodes: Vec::new(), free: Vec::new(), newest: NIL, oldest: NIL, entries: 0, budget }
    }

    pub fn len(&self) -> usize { self.map.len() }

    pub fn is_empty(&self) -> bool { self.map.is_empty() }

    /// The entries' own bytes.
    pub fn entry_bytes(&self) -> usize { self.entries }

    /// Everything the map holds: the entries and its own tables.
    pub fn bytes(&self) -> usize {
        self.entries
            + table_bytes(self.map.capacity(), std::mem::size_of::<(K, usize)>())
            + self.nodes.capacity() * std::mem::size_of::<Option<Node<K, V>>>()
            + self.free.capacity() * std::mem::size_of::<usize>()
    }

    /// The value for `key`, now the most recently used.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        let at = *self.map.get(key)?;
        self.unlink(at);
        self.link_newest(at);
        self.nodes[at].as_ref().map(|n| &n.value)
    }

    /// Keeps `value` under `key` as `bytes` bytes, the most recently used.
    /// An entry it replaces gives its bytes back. Past the budget the
    /// oldest entries go, though never the one just put in.
    pub fn insert(&mut self, key: K, value: V, bytes: usize) {
        if let Some(at) = self.map.get(&key).copied() {
            self.unlink(at);
            if let Some(old) = self.nodes[at].as_mut() {
                self.entries = self.entries - old.bytes + bytes;
                old.value = value;
                old.bytes = bytes;
            }
            self.link_newest(at);
        } else {
            let node = Node { key: key.clone(), value, bytes, newer: NIL, older: NIL };
            let at = match self.free.pop() {
                Some(at) => { self.nodes[at] = Some(node); at }
                None => { self.nodes.push(Some(node)); self.nodes.len() - 1 }
            };
            self.map.insert(key, at);
            self.entries += bytes;
            self.link_newest(at);
        }
        while self.entries > self.budget && self.map.len() > 1 {
            let at = self.oldest;
            self.unlink(at);
            if let Some(gone) = self.nodes[at].take() {
                self.map.remove(&gone.key);
                self.entries -= gone.bytes;
            }
            self.free.push(at);
        }
    }

    /// Empties the map and lets its storage go. Returns the bytes that are
    /// really released: the tables, and the entries `unique` says nothing
    /// else holds.
    pub fn empty(&mut self, unique: impl Fn(&V) -> bool) -> usize {
        let held: usize = self.nodes.iter().flatten().filter(|n| !unique(&n.value)).map(|n| n.bytes).sum();
        let freed = self.bytes() - held;
        *self = Lru::new(self.budget);
        freed
    }

    fn unlink(&mut self, at: usize) {
        let Some((newer, older)) = self.nodes[at].as_ref().map(|n| (n.newer, n.older)) else { return };
        match newer {
            NIL => self.newest = older,
            n => if let Some(node) = self.nodes[n].as_mut() { node.older = older },
        }
        match older {
            NIL => self.oldest = newer,
            o => if let Some(node) = self.nodes[o].as_mut() { node.newer = newer },
        }
    }

    fn link_newest(&mut self, at: usize) {
        let was = self.newest;
        if let Some(node) = self.nodes[at].as_mut() {
            node.newer = NIL;
            node.older = was;
        }
        match was {
            NIL => self.oldest = at,
            w => if let Some(node) = self.nodes[w].as_mut() { node.newer = at },
        }
        self.newest = at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_recently_used_go_first_and_the_budget_holds() {
        let mut lru: Lru<u32, u32> = Lru::new(100);
        for k in 0..5 { lru.insert(k, k, 20); }
        assert_eq!((lru.len(), lru.entry_bytes()), (5, 100));
        // Using 0 makes 1 the oldest, so the next insert drops 1.
        assert_eq!(lru.get(&0), Some(&0));
        lru.insert(5, 5, 20);
        assert_eq!(lru.get(&1), None);
        assert!(lru.get(&0).is_some() && lru.get(&5).is_some());
        for k in 6..200 {
            lru.insert(k, k, 7 + k as usize % 13);
            assert!(lru.entry_bytes() <= 100, "{} bytes after {k}", lru.entry_bytes());
        }
        // One entry past the budget alone is still kept.
        lru.insert(1000, 0, 500);
        assert_eq!((lru.len(), lru.entry_bytes()), (1, 500));
    }

    #[test]
    fn an_insert_that_replaces_gives_the_old_bytes_back() {
        let mut lru: Lru<&str, u8> = Lru::new(1 << 20);
        lru.insert("a", 1, 300);
        lru.insert("a", 2, 120);
        assert_eq!((lru.len(), lru.entry_bytes()), (1, 120));
        assert_eq!(lru.get(&"a"), Some(&2));
        let one = lru.bytes();
        assert!(one >= 120 + table_bytes(1, std::mem::size_of::<(&str, usize)>()));
    }

    #[test]
    fn emptying_frees_the_storage_and_counts_only_what_is_let_go() {
        let mut lru: Lru<u32, std::sync::Arc<Vec<u8>>> = Lru::new(1 << 20);
        let kept = std::sync::Arc::new(vec![0u8; 50]);
        lru.insert(1, kept.clone(), 50);
        lru.insert(2, std::sync::Arc::new(vec![0u8; 70]), 70);
        let before = lru.bytes();
        let freed = lru.empty(|v| std::sync::Arc::strong_count(v) == 1);
        assert_eq!(freed, before - 50, "the entry still held elsewhere is not counted");
        assert_eq!((lru.len(), lru.bytes()), (0, 0));
        lru.insert(3, kept, 50);
        assert_eq!(lru.get(&3).map(|v| v.len()), Some(50));
    }

    #[test]
    fn table_bytes_follow_the_bucket_counts() {
        assert_eq!(table_bytes(0, 8), 0);
        assert_eq!(table_bytes(3, 8), 4 * 8 + 4 + 16);
        assert_eq!(table_bytes(7, 8), 8 * 8 + 8 + 16);
        assert_eq!(table_bytes(14, 8), 16 * 8 + 16 + 16);
        assert_eq!(table_bytes(28, 8), 32 * 8 + 32 + 16);
        let mut m: HashMap<u32, u32> = HashMap::new();
        m.insert(1, 1);
        assert_eq!(table_bytes(m.capacity(), 8), 4 * 8 + 4 + 16);
    }
}
