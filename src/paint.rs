//! Draws the visible part of the tree into cells.

use crate::cell::{Buffer, Pool, Rect, Tile};
use crate::element::Look;
use crate::highlight;
use crate::image::{Image, Shown};
use crate::list::Mark;
use crate::style::Style;
use crate::text::clusters;
use crate::tree::{Kind, NodeId, Tree};

/// Marks the part that shows, in a column of its own.
pub(crate) const SCROLLBAR: char = '┃';

/// A region that takes mouse events, in paint order.
pub(crate) struct Target {
    pub(crate) rect: Rect,
    pub(crate) node: NodeId,
    /// Where the node begins, which may be out of sight.
    pub(crate) origin: (i32, i32),
}

pub(crate) struct Painter<'a> {
    pub(crate) tree: &'a mut Tree,
    pub(crate) pool: &'a mut Pool,
    pub(crate) buffer: &'a mut Buffer,
    pub(crate) targets: Vec<Target>,
    pub(crate) cursor: Option<(usize, usize)>,
    /// What is drawn goes to the terminal's history and stays there.
    pub(crate) for_history: bool,
}

impl<'a> Painter<'a> {
    pub(crate) fn new(tree: &'a mut Tree, pool: &'a mut Pool, buffer: &'a mut Buffer) -> Self {
        Self {
            tree,
            pool,
            buffer,
            targets: Vec::new(),
            cursor: None,
            for_history: false,
        }
    }

    /// Draws a root with its top left corner at `origin`.
    pub(crate) fn root(&mut self, root: NodeId, origin: (i32, i32), clip: Rect, marks: &[Mark]) {
        let clip = clip.intersect(self.buffer.bounds());
        self.children(root, origin, clip, marks);
    }

    fn children(&mut self, id: NodeId, origin: (i32, i32), clip: Rect, marks: &[Mark]) {
        for index in 0..self.tree.node(id).children.len() {
            let child = self.tree.node(id).children[index];
            self.node(child, origin, clip, marks);
        }
    }

    fn node(&mut self, id: NodeId, (x, y): (i32, i32), clip: Rect, marks: &[Mark]) {
        if matches!(
            self.tree.node(id).kind,
            Kind::Empty | Kind::Fragment | Kind::Component(_)
        ) {
            return self.children(id, (x, y), clip, marks);
        }
        let local = self.tree.rect(id);
        let rect = Rect::sized(x + local.x0, y + local.y0, local.width(), local.height());
        let seen = rect.intersect(clip);
        match &self.tree.node(id).kind {
            Kind::View(look) => {
                let look = look.clone();
                if !seen.is_empty() {
                    self.view(id, &look, rect, seen);
                }
                let (clip, (scroll, _)) = if look.clip {
                    let inside = self.tree.inside(id);
                    let inside = Rect {
                        x0: rect.x0 + inside.x0,
                        y0: rect.y0 + inside.y0,
                        x1: rect.x0 + inside.x1,
                        y1: rect.y0 + inside.y1,
                    };
                    let content = self.tree.scroll_into_view(id);
                    if look.scrollbar {
                        let track = Rect {
                            x0: inside.x1,
                            x1: rect.x1,
                            ..inside
                        };
                        self.scrollbar(track, content, seen);
                    }
                    (seen.intersect(inside), content)
                } else {
                    (clip, (0, 0))
                };
                if !clip.is_empty() {
                    self.children(id, (rect.x0, rect.y0 - scroll), clip, marks);
                }
            }
            Kind::Text(_) if !seen.is_empty() => self.text(id, rect, seen, marks),
            Kind::Image(image) if !seen.is_empty() => {
                let image = image.clone();
                self.image(&image, rect, seen);
            }
            Kind::List(_) if !seen.is_empty() => {
                self.target(id, rect, seen);
                let mut list = self.tree.take_list(id);
                list.paint(self, rect, seen);
                self.tree.put_list(id, list);
            }
            _ => {}
        }
    }

    /// Draws which rows of the content of a clipped view show, unless all do.
    fn scrollbar(&mut self, track: Rect, (scroll, rows): (i32, i32), seen: Rect) {
        let height = track.height();
        if rows <= height || height == 0 {
            return;
        }
        let size = (height * height / rows).max(1);
        let free = height - size;
        let hidden = rows - height;
        // At either end only when there is nothing more that way.
        let top = match scroll {
            0 => 0,
            scroll if scroll == hidden => free,
            scroll => (scroll * free / hidden).clamp(1.min(free), (free - 1).max(0)),
        };
        for y in track.y0 + top..track.y0 + top + size {
            self.glyph((track.x0, y), SCROLLBAR, &Style::new().dim(), seen);
        }
    }

    fn target(&mut self, node: NodeId, rect: Rect, seen: Rect) {
        self.targets.push(Target {
            rect: seen,
            node,
            origin: (rect.x0, rect.y0),
        });
    }

    fn view(&mut self, id: NodeId, look: &Look, rect: Rect, seen: Rect) {
        let is_target = look.bg.is_some()
            || look.border.is_some()
            || look.on_click.is_some()
            || look.on_wheel.is_some();
        if is_target {
            self.target(id, rect, seen);
        }
        if let Some(bg) = look.bg {
            // Text below an overlay must not show through it.
            self.buffer.clear(seen);
            self.buffer.fill(seen, bg);
        }
        if let Some((glyph, style)) = &look.bar {
            for y in seen.y0..seen.y1 {
                self.glyph((rect.x0, y), *glyph, style, seen);
            }
        }
        if let Some((glyph, style)) = &look.rule {
            for x in seen.x0..seen.x1 {
                self.glyph((x, rect.y0), *glyph, style, seen);
            }
        }
        let Some((border, style)) = &look.border else {
            return;
        };
        if look.bg.is_none() {
            self.buffer.clear(seen);
        }
        let chars = border.chars();
        let (right, bottom) = (rect.x1 - 1, rect.y1 - 1);
        for x in rect.x0..rect.x1 {
            let (top, low) = match x {
                x if x == rect.x0 => (chars.top_left, chars.bottom_left),
                x if x == right => (chars.top_right, chars.bottom_right),
                _ => (chars.top, chars.bottom),
            };
            self.glyph((x, rect.y0), top, style, seen);
            self.glyph((x, bottom), low, style, seen);
        }
        for y in rect.y0 + 1..bottom {
            self.glyph((rect.x0, y), chars.left, style, seen);
            self.glyph((right, y), chars.right, style, seen);
        }
    }

    /// Draws one narrow character.
    pub(crate) fn glyph(&mut self, (x, y): (i32, i32), c: char, style: &Style, clip: Rect) {
        if clip.contains(x, y) {
            let brush = self.pool.brush(style);
            let text = c.encode_utf8(&mut [0; 4]).to_owned();
            self.buffer.put((x, y), 1, &text, brush, self.pool);
        }
    }

    fn image(&mut self, image: &Image, rect: Rect, clip: Rect) {
        let area = (rect.width(), rect.height());
        let shown = self
            .tree
            .store
            .gallery
            .borrow_mut()
            .show(image, area, self.for_history);
        match shown {
            Shown::Blank => {}
            Shown::Words => self.line(image.description(), &Style::new().dim(), rect, clip),
            Shown::Pixels {
                color,
                mark,
                columns,
                rows,
            } => {
                let brush = self.pool.brush(&Style::new().fg(color));
                for row in 0..rows {
                    for column in 0..columns {
                        let at = (rect.x0 + i32::from(column), rect.y0 + i32::from(row));
                        if clip.contains(at.0, at.1) {
                            let tile = Tile { column, row, mark };
                            self.buffer.put_tile(at, tile, brush);
                        }
                    }
                }
            }
            Shown::Blocks(blocks) => {
                for (y, row) in (rect.y0..).zip(blocks.rows()) {
                    for (x, cell) in (rect.x0..).zip(row) {
                        let (glyph, style) = match *cell {
                            [Some(upper), Some(lower)] => ('▀', Style::new().fg(upper).bg(lower)),
                            [Some(upper), None] => ('▀', Style::new().fg(upper)),
                            [None, Some(lower)] => ('▄', Style::new().fg(lower)),
                            [None, None] => continue,
                        };
                        self.glyph((x, y), glyph, &style, clip);
                    }
                }
            }
        }
    }

    /// Draws text on one row, cut off at the end of `rect`.
    fn line(&mut self, text: &str, style: &Style, rect: Rect, clip: Rect) {
        let brush = self.pool.brush(style);
        let mut x = rect.x0;
        for cluster in clusters(text, 0..text.len()) {
            let end = x + cluster.width_at(0) as i32;
            if end > clip.x1 {
                break;
            }
            if end > x && x >= clip.x0 && rect.y0 >= clip.y0 {
                let at = (x, rect.y0);
                self.buffer
                    .put(at, (end - x) as usize, cluster.text, brush, self.pool);
            }
            x = end;
        }
    }

    /// Draws what stands left of a text at `rect`.
    fn gutter(&mut self, id: NodeId, rect: Rect, clip: Rect) {
        let node = self.tree.text_mut(id);
        let Some(gutter) = node.text.gutter().cloned() else {
            return;
        };
        let inside = node.text.inside(rect);
        let (lines, content) = node.lines(inside.width());
        let rows = lines.rows.iter().enumerate();
        let mut shown = rows
            .skip((clip.y0 - rect.y0) as usize)
            .take(clip.height() as usize)
            .peekable();
        let above = shown.peek().map_or(0, |(_, line)| line.range().start);
        let mut line = content[..above].matches('\n').count();
        let mut marks = Vec::new();
        for (row, shown) in shown {
            let start = shown.range().start;
            // A row that does not begin a line goes on with one.
            if start == 0 || content.as_bytes()[start - 1] == b'\n' {
                line += usize::from(start > above);
                marks.push((rect.y0 + row as i32, gutter.mark(line)));
            }
        }
        let clip = Rect {
            x1: clip.x1.min(inside.x0),
            ..clip
        };
        for (y, (mark, style)) in marks {
            let row = Rect::sized(rect.x0, y, rect.width(), 1);
            self.line(&mark, &style, row, clip);
        }
    }

    fn text(&mut self, id: NodeId, rect: Rect, clip: Rect, marks: &[Mark]) {
        self.gutter(id, rect, clip);
        let inside = self.tree.text_mut(id).text.inside(rect);
        if let Some(editing) = self.tree.text_mut(id).text.edited() {
            editing.pane.columns.set(inside.width() as usize);
            self.target(id, inside, clip);
        }
        let store = self.tree.store.clone();
        let node = self.tree.text_mut(id);
        let columns = inside.width() as usize;
        let lines = node.shape.at(&node.text, columns);
        let rect = Rect {
            x0: inside.x0 - node.text.scroll(lines, columns),
            ..inside
        };
        let content = node.text.content();
        let first = (clip.y0 - rect.y0) as usize;
        let last = ((clip.y1 - rect.y0) as usize).min(lines.rows.len());
        let shown = &lines.rows[first.min(last)..last];
        if let (Some(code), Some(line)) = (node.text.code(), shown.last()) {
            let mut highlighter = store.highlighter.borrow_mut();
            highlighter.prepare(&mut node.sheet, code, line.range().end);
        }
        let sheet = node.sheet.as_ref().map(|sheet| sheet.borrow());
        for (offset, line) in shown.iter().enumerate() {
            let y = clip.y0 + offset as i32;
            let mut column = line.indent as usize;
            let mut brush = self.pool.brush(&Style::new());
            let pieces = node
                .text
                .styles(line.range())
                .flat_map(|(range, style, is_colored)| {
                    let sheet = sheet.as_deref().filter(|_| !is_colored);
                    highlight::styles(sheet, range, style)
                });
            for (range, style) in pieces {
                brush = self.pool.brush(&style);
                for cluster in clusters(content, range) {
                    let width = cluster.width_at(column);
                    let x = rect.x0 + column as i32;
                    column += width;
                    if width == 0 || x < clip.x0 {
                        continue;
                    }
                    if x + width as i32 > clip.x1 {
                        break;
                    }
                    if cluster.text == "\t" {
                        for x in x..x + width as i32 {
                            self.buffer.put((x, y), 1, " ", brush, self.pool);
                        }
                    } else {
                        self.buffer
                            .put((x, y), width, cluster.text, brush, self.pool);
                    }
                }
            }
            let end = rect.x0 + column as i32;
            if line.cut && clip.contains(end, y) {
                self.buffer.put((end, y), 1, "…", brush, self.pool);
            }
        }
        for mark in marks.iter().filter(|mark| Some(mark.text) == node.ordinal) {
            let row = lines.row_of(mark.range.start).max(first);
            for (offset, line) in lines.rows[row.min(last)..last].iter().enumerate() {
                let range = line.range();
                if range.start >= mark.range.end {
                    break;
                }
                let row = row + offset;
                let column = |offset: usize| {
                    let offset = offset.clamp(range.start, range.end);
                    rect.x0 + lines.column_on(content, row, offset) as i32
                };
                let area = Rect {
                    x0: column(mark.range.start),
                    y0: rect.y0 + row as i32,
                    x1: column(mark.range.end),
                    y1: rect.y0 + row as i32 + 1,
                };
                self.buffer
                    .highlight(area.intersect(clip), self.pool.brush(&mark.style));
            }
        }
        if let Some(offset) = node.text.cursor_offset() {
            let offset = super::text::floor_offset(content, offset);
            let row = lines.row_of(offset);
            let x = rect.x0 + lines.column_on(content, row, offset) as i32;
            let y = rect.y0 + row as i32;
            // Past the last column, the cursor waits on it.
            let x = x.min(clip.x1 - 1);
            if clip.contains(x, y) {
                self.cursor = Some((x as usize, y as usize));
            }
        }
    }
}
