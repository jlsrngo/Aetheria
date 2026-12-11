//! Zero-memset fixed traversal stacks for BVH4 queries.
use std::mem::MaybeUninit;

/// Zero-memset fixed stack for `(child, entry_dist)` BVH4 traversal.
#[derive(Clone, Copy)]
pub(crate) struct StackItem {
    pub(crate) child: u32,
    pub(crate) dist: f32,
}

pub(crate) struct FastStackDist {
    pub(crate) buf: [MaybeUninit<StackItem>; 64],
    pub(crate) len: usize,
    pub(crate) overflow: Vec<StackItem>,
}

impl FastStackDist {
    #[inline(always)]
    pub(crate) fn new(root: StackItem) -> Self {
        let mut buf: [MaybeUninit<StackItem>; 64] = unsafe { MaybeUninit::uninit().assume_init() };
        buf[0].write(root);
        Self {
            buf,
            len: 1,
            overflow: Vec::new(),
        }
    }

    #[inline(always)]
    pub(crate) fn push(&mut self, v: StackItem) {
        if self.len < 64 {
            self.buf[self.len].write(v);
            self.len += 1;
        } else {
            self.overflow.push(v);
        }
    }

    #[inline(always)]
    pub(crate) fn pop(&mut self) -> Option<StackItem> {
        if !self.overflow.is_empty() {
            return self.overflow.pop();
        }
        if self.len > 0 {
            self.len -= 1;
            Some(unsafe { self.buf[self.len].assume_init() })
        } else {
            None
        }
    }
}

/// Zero-memset fixed stack for `u32` node/leaf traversal (`any_hit`, `self_intersections`).
pub(crate) struct FastStackU32 {
    pub(crate) buf: [MaybeUninit<u32>; 64],
    pub(crate) len: usize,
    pub(crate) overflow: Vec<u32>,
}

impl FastStackU32 {
    #[inline(always)]
    pub(crate) fn new(root: u32) -> Self {
        let mut buf: [MaybeUninit<u32>; 64] = unsafe { MaybeUninit::uninit().assume_init() };
        buf[0].write(root);
        Self {
            buf,
            len: 1,
            overflow: Vec::new(),
        }
    }

    #[inline(always)]
    pub(crate) fn reset(&mut self, root: u32) {
        self.overflow.clear();
        self.buf[0].write(root);
        self.len = 1;
    }

    #[inline(always)]
    pub(crate) fn push(&mut self, v: u32) {
        if self.len < 64 {
            self.buf[self.len].write(v);
            self.len += 1;
        } else {
            self.overflow.push(v);
        }
    }

    #[inline(always)]
    pub(crate) fn pop(&mut self) -> Option<u32> {
        if !self.overflow.is_empty() {
            return self.overflow.pop();
        }
        if self.len > 0 {
            self.len -= 1;
            Some(unsafe { self.buf[self.len].assume_init() })
        } else {
            None
        }
    }
}
