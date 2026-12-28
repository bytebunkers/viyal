use std::collections::HashSet;

pub trait Trace {
    fn trace(&self, gc: &mut Gc);
}

#[derive(Debug, Default)]
pub struct Gc {
    roots: HashSet<usize>,
    marked: HashSet<usize>,
}

impl Gc {
    pub fn new() -> Self {
        Self {
            roots: HashSet::new(),
            marked: HashSet::new(),
        }
    }

    pub fn add_root(&mut self, handle: usize) {
        self.roots.insert(handle);
    }

    pub fn remove_root(&mut self, handle: usize) {
        self.roots.remove(&handle);
    }

    pub fn root_count(&self) -> usize {
        self.roots.len()
    }

    pub fn mark(&mut self, handle: usize) -> bool {
        self.marked.insert(handle)
    }

    pub fn is_marked(&self, handle: usize) -> bool {
        self.marked.contains(&handle)
    }

    pub fn clear_marks(&mut self) {
        self.marked.clear();
    }

    pub fn roots(&self) -> impl Iterator<Item = usize> + '_ {
        self.roots.iter().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gc_root_and_mark_tracking() {
        let mut gc = Gc::new();
        gc.add_root(10);
        gc.add_root(20);
        assert_eq!(gc.root_count(), 2);

        assert!(gc.mark(10));
        assert!(!gc.mark(10)); // already marked
        assert!(gc.is_marked(10));
        assert!(!gc.is_marked(20));

        gc.remove_root(10);
        assert_eq!(gc.root_count(), 1);
        gc.clear_marks();
        assert!(!gc.is_marked(10));
    }
}
