//! Traversal stack push ordering (farthest-first insertion).

use super::stacks::{FastStackDist, FastStackU32, StackItem};

/// Push up to 4 hit children onto `stack` sorted FARTHEST first so NEAREST pops first.
#[inline(always)]
pub(crate) fn push_sorted_desc_dist(
    stack: &mut FastStackDist,
    mut items: [StackItem; 4],
    n: usize,
) {
    match n {
        0 => {}
        1 => stack.push(items[0]),
        2 => {
            if items[0].dist < items[1].dist {
                items.swap(0, 1);
            }
            stack.push(items[0]);
            stack.push(items[1]);
        }
        3 => {
            if items[0].dist < items[1].dist {
                items.swap(0, 1);
            }
            if items[1].dist < items[2].dist {
                items.swap(1, 2);
            }
            if items[0].dist < items[1].dist {
                items.swap(0, 1);
            }
            stack.push(items[0]);
            stack.push(items[1]);
            stack.push(items[2]);
        }
        _ => {
            if items[0].dist < items[1].dist {
                items.swap(0, 1);
            }
            if items[2].dist < items[3].dist {
                items.swap(2, 3);
            }
            if items[0].dist < items[2].dist {
                items.swap(0, 2);
            }
            if items[1].dist < items[3].dist {
                items.swap(1, 3);
            }
            if items[1].dist < items[2].dist {
                items.swap(1, 2);
            }
            stack.push(items[0]);
            stack.push(items[1]);
            stack.push(items[2]);
            stack.push(items[3]);
        }
    }
}

/// Push up to 4 hit children onto a `u32` stack sorted FARTHEST first so NEAREST pops first (`any_hit`).
#[inline(always)]
pub(crate) fn push_sorted_desc_u32(
    stack: &mut FastStackU32,
    mut c: [u32; 4],
    mut d: [f32; 4],
    n: usize,
) {
    match n {
        0 => {}
        1 => stack.push(c[0]),
        2 => {
            if d[0] < d[1] {
                c.swap(0, 1);
            }
            stack.push(c[0]);
            stack.push(c[1]);
        }
        3 => {
            if d[0] < d[1] {
                c.swap(0, 1);
                d.swap(0, 1);
            }
            if d[1] < d[2] {
                c.swap(1, 2);
                d.swap(1, 2);
            }
            if d[0] < d[1] {
                c.swap(0, 1);
            }
            stack.push(c[0]);
            stack.push(c[1]);
            stack.push(c[2]);
        }
        _ => {
            if d[0] < d[1] {
                c.swap(0, 1);
                d.swap(0, 1);
            }
            if d[2] < d[3] {
                c.swap(2, 3);
                d.swap(2, 3);
            }
            if d[0] < d[2] {
                c.swap(0, 2);
                d.swap(0, 2);
            }
            if d[1] < d[3] {
                c.swap(1, 3);
                d.swap(1, 3);
            }
            if d[1] < d[2] {
                c.swap(1, 2);
            }
            stack.push(c[0]);
            stack.push(c[1]);
            stack.push(c[2]);
            stack.push(c[3]);
        }
    }
}
