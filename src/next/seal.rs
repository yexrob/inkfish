//! How much of an item that is still being written will stay as it is.

use super::text::floor_offset;
use super::tree::{Kind, NodeId, Tree};

/// A place in an item, found again at any width and after the item was
/// mounted anew.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Place {
    /// Which child to take, from the item's root down.
    path: Vec<usize>,
    end: End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// Below this many children of a view.
    Children(usize),
    /// Above the row with this byte of a text.
    Byte(usize),
}

impl Tree {
    /// The place in an item above which nothing changes any more.
    pub(super) fn sealed_place(&self, item: NodeId) -> Option<Place> {
        let mut place = None;
        self.find_sealed(item, &mut Vec::new(), &mut place);
        place
    }

    /// Moves `place` down to the last one below `id`. Returns false when the
    /// search ends there, at something still being written.
    fn find_sealed(&self, id: NodeId, path: &mut Vec<usize>, place: &mut Option<Place>) -> bool {
        let node = self.node(id);
        let mut reach = |path: &[usize], end| {
            let path = path.to_vec();
            *place = Some(Place { path, end });
        };
        let sealed = match &node.kind {
            Kind::Text(text) => {
                let content = text.text.content();
                let Some(sealed) = text.text.sealed_bytes() else {
                    return true;
                };
                let sealed = floor_offset(content, sealed);
                // What follows on the last line may wrap it anew.
                if let Some(end) = content[..sealed].rfind('\n') {
                    reach(path, End::Byte(end + 1));
                }
                return sealed == content.len();
            }
            Kind::View(look) => look.sealed,
            _ => None,
        };
        let count = node.children.len();
        let look_into = match sealed {
            Some(sealed) if sealed >= count => count..count,
            Some(sealed) => sealed..sealed + 1,
            None => 0..count,
        };
        if let Some(sealed @ 1..) = sealed {
            reach(path, End::Children(sealed.min(count)));
        }
        for index in look_into {
            path.push(index);
            let go_on = self.find_sealed(node.children[index], path, place);
            path.pop();
            if !go_on {
                return false;
            }
        }
        sealed.is_none_or(|sealed| sealed >= count)
    }

    /// How many rows of an item, laid out, are above `place`.
    pub(super) fn rows_above(&mut self, item: NodeId, place: &Place) -> Option<i32> {
        let (mut id, mut y) = (item, 0);
        for &index in &place.path {
            id = *self.node(id).children.get(index)?;
            if self.is_host(id) {
                y += self.rect(id).y0;
            }
        }
        match place.end {
            End::Children(count) => {
                let children = self.node(id).children.get(..count)?;
                Some(y + self.bottom(children).unwrap_or(0))
            }
            End::Byte(offset) => {
                let rect = self.is_host(id).then(|| self.rect(id))?;
                let Kind::Text(text) = &mut self.node_mut(id).kind else {
                    return None;
                };
                let width = text.text.beside_gutter(rect).width();
                Some(y + text.lines(width).0.row_of(offset) as i32)
            }
        }
    }

    /// Where the last of `nodes` that takes up space ends.
    pub(super) fn bottom(&self, nodes: &[NodeId]) -> Option<i32> {
        nodes.iter().rev().find_map(|&id| {
            if self.is_host(id) {
                Some(self.rect(id).y1)
            } else {
                self.bottom(&self.node(id).children)
            }
        })
    }
}
