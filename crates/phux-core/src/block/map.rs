//! [`Map`]: an ordered map that copies for free.
//!
//! A request is carried out on a copy of the whole host. This makes the copy
//! one pointer, and a change to it a handful of nodes: the ones on the way
//! down to the key. Everything else stays shared with the original.
//!
//! It is a height-balanced tree. Only what the model needs is here.

use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

type Link<K, V> = Option<Arc<Node<K, V>>>;

#[derive(Clone)]
struct Node<K, V> {
    key: K,
    value: V,
    /// Levels below and including this one.
    height: u8,
    left: Link<K, V>,
    right: Link<K, V>,
}

/// An ordered map whose copies share what they have in common.
pub(super) struct Map<K, V> {
    root: Link<K, V>,
    len: usize,
}

/// An ordered set, on the same terms.
pub(super) type Set<K> = Map<K, ()>;

impl<K, V> Clone for Map<K, V> {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
            len: self.len,
        }
    }
}

impl<K, V> Default for Map<K, V> {
    fn default() -> Self {
        Self { root: None, len: 0 }
    }
}

impl<K: fmt::Debug, V: fmt::Debug> fmt::Debug for Map<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<K: PartialEq, V: PartialEq> PartialEq for Map<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}

impl<K: Eq, V: Eq> Eq for Map<K, V> {}

impl<K, V> Map<K, V> {
    pub(super) const fn len(&self) -> usize {
        self.len
    }

    /// Every entry, in order.
    pub(super) fn iter(&self) -> Entries<'_, K, V> {
        self.starting(|_| false)
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, value)| value)
    }

    /// Entries in order from the first key `before` is false for. It must be
    /// true for some first keys and false for all the rest.
    pub(super) fn starting(&self, before: impl Fn(&K) -> bool) -> Entries<'_, K, V> {
        let mut path = Vec::new();
        let mut at = &self.root;
        while let Some(node) = at {
            step();
            if before(&node.key) {
                at = &node.right;
            } else {
                path.push(&**node);
                at = &node.left;
            }
        }
        Entries { path }
    }

    /// Every entry, last key first.
    pub(super) fn backwards(&self) -> impl Iterator<Item = (&K, &V)> {
        let mut path = Vec::new();
        let mut at = &self.root;
        std::iter::from_fn(move || {
            while let Some(node) = at {
                step();
                path.push(&**node);
                at = &node.right;
            }
            let node: &Node<K, V> = path.pop()?;
            at = &node.left;
            Some((&node.key, &node.value))
        })
    }
}

impl<K: Ord, V> Map<K, V> {
    pub(super) fn get(&self, key: &K) -> Option<&V> {
        let mut at = &self.root;
        while let Some(node) = at {
            step();
            at = match key.cmp(&node.key) {
                Ordering::Less => &node.left,
                Ordering::Greater => &node.right,
                Ordering::Equal => return Some(&node.value),
            };
        }
        None
    }

    pub(super) fn contains_key(&self, key: &K) -> bool {
        self.get(key).is_some()
    }
}

impl<K: Ord + Clone, V: Clone> Map<K, V> {
    /// Put an entry; the value it replaces, if the key was there.
    pub(super) fn insert(&mut self, key: K, value: V) -> Option<V> {
        let old = insert(&mut self.root, key, value);
        self.len += usize::from(old.is_none());
        old
    }

    /// Take an entry out.
    pub(super) fn remove(&mut self, key: &K) -> Option<V> {
        // Looking first keeps a miss from copying the way down.
        if !self.contains_key(key) {
            return None;
        }
        let old = remove(&mut self.root, key);
        self.len -= usize::from(old.is_some());
        old
    }
}

impl<K: Ord + Clone, V: Clone> FromIterator<(K, V)> for Map<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(entries: I) -> Self {
        let mut map = Self::default();
        for (key, value) in entries {
            map.insert(key, value);
        }
        map
    }
}

/// Entries of a [`Map`] in order: the nodes still to visit, nearest last.
pub(super) struct Entries<'a, K, V> {
    path: Vec<&'a Node<K, V>>,
}

impl<'a, K, V> Iterator for Entries<'a, K, V> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<Self::Item> {
        let node = self.path.pop()?;
        let mut at = &node.right;
        while let Some(next) = at {
            step();
            self.path.push(next);
            at = &next.left;
        }
        Some((&node.key, &node.value))
    }
}

fn height<K, V>(link: &Link<K, V>) -> u8 {
    link.as_ref().map_or(0, |node| node.height)
}

impl<K, V> Node<K, V> {
    fn measure(&mut self) {
        self.height = 1 + height(&self.left).max(height(&self.right));
    }
}

fn insert<K: Ord + Clone, V: Clone>(link: &mut Link<K, V>, key: K, value: V) -> Option<V> {
    let Some(node) = link else {
        *link = Some(Arc::new(Node {
            key,
            value,
            height: 1,
            left: None,
            right: None,
        }));
        return None;
    };
    step();
    let node = Arc::make_mut(node);
    let old = match key.cmp(&node.key) {
        Ordering::Less => insert(&mut node.left, key, value),
        Ordering::Greater => insert(&mut node.right, key, value),
        Ordering::Equal => return Some(std::mem::replace(&mut node.value, value)),
    };
    if old.is_none() {
        balance(link);
    }
    old
}

fn remove<K: Ord + Clone, V: Clone>(link: &mut Link<K, V>, key: &K) -> Option<V> {
    let node = Arc::make_mut(link.as_mut()?);
    step();
    let old = match key.cmp(&node.key) {
        Ordering::Less => remove(&mut node.left, key),
        Ordering::Greater => remove(&mut node.right, key),
        Ordering::Equal => {
            let old = node.value.clone();
            // The next key takes its place; without one, the left side does.
            match take_first(&mut node.right) {
                Some((key, value)) => {
                    node.key = key;
                    node.value = value;
                }
                None => *link = node.left.take(),
            }
            Some(old)
        }
    };
    balance(link);
    old
}

/// Take out the entry with the lowest key.
fn take_first<K: Ord + Clone, V: Clone>(link: &mut Link<K, V>) -> Option<(K, V)> {
    let node = Arc::make_mut(link.as_mut()?);
    step();
    let first = take_first(&mut node.left);
    if first.is_some() {
        balance(link);
        return first;
    }
    let entry = (node.key.clone(), node.value.clone());
    *link = node.right.take();
    Some(entry)
}

/// Make one side at most one level deeper than the other again.
fn balance<K: Ord + Clone, V: Clone>(link: &mut Link<K, V>) {
    let Some(node) = link.as_mut().map(Arc::make_mut) else {
        return;
    };
    let (left, right) = (height(&node.left), height(&node.right));
    if left > right + 1 {
        if leans(&node.left, Ordering::Less) {
            rotate_left(&mut node.left);
        }
        rotate_right(link);
    } else if right > left + 1 {
        if leans(&node.right, Ordering::Greater) {
            rotate_right(&mut node.right);
        }
        rotate_left(link);
    } else {
        node.measure();
    }
}

/// Whether a node's left side compares so to its right.
fn leans<K, V>(link: &Link<K, V>, how: Ordering) -> bool {
    let sides = link.as_ref();
    sides.is_some_and(|node| height(&node.left).cmp(&height(&node.right)) == how)
}

fn rotate_right<K: Clone, V: Clone>(link: &mut Link<K, V>) {
    let Some(mut top) = link.take() else {
        return;
    };
    let node = Arc::make_mut(&mut top);
    let Some(mut up) = node.left.take() else {
        *link = Some(top);
        return;
    };
    let new = Arc::make_mut(&mut up);
    node.left = new.right.take();
    node.measure();
    new.right = Some(top);
    new.measure();
    *link = Some(up);
}

fn rotate_left<K: Clone, V: Clone>(link: &mut Link<K, V>) {
    let Some(mut top) = link.take() else {
        return;
    };
    let node = Arc::make_mut(&mut top);
    let Some(mut up) = node.right.take() else {
        *link = Some(top);
        return;
    };
    let new = Arc::make_mut(&mut up);
    node.right = new.left.take();
    node.measure();
    new.left = Some(top);
    new.measure();
    *link = Some(up);
}

/// Counts one node or one leaf of a layout visited, in this crate's own tests. That is how they tell
/// a request that looks at what it touches from one that looks at the whole
/// host, without a clock.
#[cfg(not(test))]
pub(super) const fn step() {}

#[cfg(test)]
pub(super) fn step() {
    STEPS.set(STEPS.get() + 1);
}

#[cfg(test)]
thread_local! {
    static STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Nodes visited by this thread so far.
#[cfg(test)]
pub(super) fn steps() -> u64 {
    STEPS.get()
}

/// Do `work` without counting it.
#[cfg(debug_assertions)]
pub(super) fn uncounted<T>(work: impl FnOnce() -> T) -> T {
    #[cfg(test)]
    let steps = STEPS.get();
    let done = work();
    #[cfg(test)]
    STEPS.set(steps);
    done
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use proptest::prelude::*;

    use super::*;

    /// Order, heights and balance, all the way down; the height.
    fn sound<K: Ord, V>(link: &Link<K, V>) -> u8 {
        let Some(node) = link else {
            return 0;
        };
        let (left, right) = (sound(&node.left), sound(&node.right));
        assert!(
            left.abs_diff(right) <= 1,
            "one side is {left}, the other {right}"
        );
        assert_eq!(node.height, 1 + left.max(right));
        assert!(node.left.as_ref().is_none_or(|left| left.key < node.key));
        assert!(node.right.as_ref().is_none_or(|right| right.key > node.key));
        node.height
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1000))]

        #[test]
        fn it_is_the_standard_map_and_its_copies_stand_still(
            steps in prop::collection::vec((any::<bool>(), 0..40_u8, any::<u8>()), 0..120),
            from in 0..42_u8,
        ) {
            let (mut map, mut known) = (Map::default(), BTreeMap::new());
            let mut copies = Vec::new();
            for (put, key, value) in steps {
                copies.push((map.clone(), known.clone()));
                if put {
                    prop_assert_eq!(map.insert(key, value), known.insert(key, value));
                } else {
                    prop_assert_eq!(map.remove(&key), known.remove(&key));
                }
                prop_assert_eq!(map.len(), known.len());
                prop_assert_eq!(map.get(&key), known.get(&key));
                sound(&map.root);
            }
            copies.push((map, known));
            for (map, known) in copies {
                prop_assert!(map.iter().eq(known.iter()));
                prop_assert!(map.backwards().eq(known.iter().rev()));
                prop_assert!(map.starting(|key| *key < from).eq(known.range(from..)));
            }
        }
    }
}
