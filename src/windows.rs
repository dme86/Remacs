//! Window views are separate from buffer ownership. Every buffer still has one
//! document and undo history; any number of windows may display that document.
use super::*;

pub(super) const MIN_WINDOW_WIDTH: usize = 20;
const MAX_WINDOWS: usize = 16;

#[derive(Clone, Debug)]
pub(super) struct Window {
    pub id: u64,
    pub buffer_id: u64,
    pub row: usize,
    pub col: usize,
    pub scroll_row: usize,
    pub scroll_col: usize,
    /// Lua layout-change marker. Explicit resizing records the resulting span.
    pub weight: u32,
}

impl Window {
    pub fn initial(buffer_id: u64) -> Self {
        Self {
            id: 1,
            buffer_id,
            row: 0,
            col: 0,
            scroll_row: 0,
            scroll_col: 0,
            weight: 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PaneRect {
    pub window: usize,
    pub x: usize,
    pub width: usize,
    pub y: usize,
    /// Total rows, including the status line.
    pub height: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Axis {
    Columns,
    Rows,
}
use Axis::{Columns, Rows};

// Leaves are in the same order as Editor::windows. Internal nodes own only
// geometry, never document data or a second copy of the active view.
#[derive(Default)]
pub(super) enum Layout {
    #[default]
    Leaf,
    Split {
        axis: Axis,
        children: Box<[Layout; 2]>,
        ratio: Option<(usize, usize)>,
    },
}

impl PaneRect {
    fn span(self, axis: Axis) -> usize {
        if axis == Columns {
            self.width
        } else {
            self.height
        }
    }
    fn start(self, axis: Axis) -> usize {
        if axis == Columns {
            self.x
        } else {
            self.y
        }
    }
}

impl Layout {
    fn count(&self) -> usize {
        match self {
            Self::Leaf => 1,
            Self::Split { children, .. } => children[0].count() + children[1].count(),
        }
    }

    fn minimum(&self, dimension: Axis) -> usize {
        match self {
            Self::Leaf => {
                if dimension == Columns {
                    MIN_WINDOW_WIDTH
                } else {
                    3
                }
            }
            Self::Split { axis, children, .. } => {
                let [a, b] = children.each_ref().map(|child| child.minimum(dimension));
                if *axis == dimension {
                    a + b + usize::from(dimension == Columns)
                } else {
                    a.max(b)
                }
            }
        }
    }

    fn branch(children: &[Layout; 2], index: usize) -> (usize, usize) {
        let n = children[0].count();
        if index < n {
            (0, index)
        } else {
            (1, index - n)
        }
    }

    fn split(&mut self, index: usize, direction: Axis) {
        match self {
            Self::Leaf => {
                *self = Self::Split {
                    axis: direction,
                    children: Box::default(),
                    ratio: Some((1, 2)),
                }
            }
            Self::Split { children, .. } => {
                let (side, local) = Self::branch(children, index);
                children[side].split(local, direction);
            }
        }
    }

    fn remove(&mut self, index: usize) {
        if let Self::Split { children, .. } = self {
            let (side, local) = Self::branch(children, index);
            if matches!(children[side], Self::Leaf) {
                *self = std::mem::take(&mut children[1 - side]);
            } else {
                children[side].remove(local);
            }
        }
    }

    fn equalize(&mut self) {
        if let Self::Split {
            children, ratio, ..
        } = self
        {
            *ratio = None;
            for child in children.iter_mut() {
                child.equalize();
            }
        }
    }

    fn place(&self, rect: PaneRect, out: &mut Vec<PaneRect>) {
        let Self::Split {
            axis,
            children,
            ratio,
        } = self
        else {
            out.push(PaneRect {
                window: out.len(),
                ..rect
            });
            return;
        };
        let [a, b] = children.each_ref().map(|child| child.minimum(*axis));
        let gap = usize::from(*axis == Columns);
        let space = rect.span(*axis) - gap;
        let first = match ratio {
            Some((num, den)) => space * num / den,
            // Include the divider when distributing equal-sized columns.
            None => ((space + 2 * gap) * (a + gap) / (a + b + 2 * gap)).saturating_sub(gap),
        }
        .clamp(a, space - b);
        let mut left = rect;
        let mut right = rect;
        if *axis == Columns {
            left.width = first;
            right.x += first + gap;
            right.width = space - first;
        } else {
            left.height = first;
            right.y += first;
            right.height = space - first;
        }
        children[0].place(left, out);
        children[1].place(right, out);
    }

    // Resize the nearest enclosing split on this axis, keeping all children visible.
    fn resize(&mut self, index: usize, rects: &[PaneRect], direction: Axis, delta: isize) -> bool {
        let Self::Split {
            axis,
            children,
            ratio,
        } = self
        else {
            return false;
        };
        let (side, local) = Self::branch(children, index);
        let mid = children[0].count();
        let subset = if side == 0 {
            &rects[..mid]
        } else {
            &rects[mid..]
        };
        if children[side].resize(local, subset, direction, delta) {
            return true;
        }
        if *axis != direction {
            return false;
        }
        let span = |group: &[PaneRect]| {
            let last = group.last().unwrap();
            last.start(direction) + last.span(direction) - group[0].start(direction)
        };
        let first = span(&rects[..mid]);
        let total = first + span(&rects[mid..]);
        let change = if side == 0 {
            delta
        } else {
            delta.saturating_neg()
        };
        let width = first.saturating_add_signed(change).clamp(
            children[0].minimum(direction),
            total - children[1].minimum(direction),
        );
        *ratio = Some((width, total));
        true
    }
}

impl Editor {
    pub(super) fn active_window_id(&self) -> u64 {
        self.windows[self.active_window].id
    }

    pub(super) fn save_active_window(&mut self) {
        if self.suppress_window_sync {
            return;
        }
        let window = &mut self.windows[self.active_window];
        window.buffer_id = self.buffer_ids[self.active_slot];
        window.row = self.doc.row;
        window.col = self.doc.col;
        window.scroll_row = self.scroll_row;
        window.scroll_col = self.scroll_col;
    }

    pub(super) fn repair_window_buffers(&mut self) {
        if self.suppress_window_sync {
            return;
        }
        self.save_active_window();
        let fallback = self.windows[self.active_window].clone();
        for window in &mut self.windows {
            let index = match self
                .buffer_ids
                .iter()
                .position(|id| *id == window.buffer_id)
            {
                Some(index) => index,
                None => {
                    window.buffer_id = fallback.buffer_id;
                    window.row = fallback.row;
                    window.col = fallback.col;
                    window.scroll_row = fallback.scroll_row;
                    window.scroll_col = fallback.scroll_col;
                    self.active_slot
                }
            };
            let doc = if index == self.active_slot {
                &self.doc
            } else {
                &self.slots[index].as_ref().expect("inactive buffer").doc
            };
            window.row = window.row.min(doc.lines.len().saturating_sub(1));
            window.col = window.col.min(doc.lines[window.row].len());
            window.scroll_row = window.scroll_row.min(window.row);
            window.scroll_col = window
                .scroll_col
                .min(visual_column(&doc.lines[window.row][..window.col]));
        }
    }

    fn reset_window_input(&mut self) {
        self.dismiss_completion();
        self.dismiss_help();
        self.lsp.cancel_navigation();
        self.hover_popup = None;
        self.mode = Mode::Normal;
        self.selection = None;
        self.visual_anchor = None;
        self.sequence = Sequence::None;
        self.count = None;
        self.insert_changed = false;
        let _ = self.lua.cancel_keys();
        self.buffer_picker = None;
        self.mason_picker = None;
        self.plugin_picker = None;
        self.return_to_editor_after_switch();
    }

    fn invalidate_window_view(&mut self) {
        self.screen.lines.iter_mut().for_each(|line| *line = None);
        self.screen.origin = None;
        self.screen.status = None;
    }

    pub(super) fn window_focus(&mut self, id: u64) -> bool {
        let Some(index) = self.windows.iter().position(|window| window.id == id) else {
            self.message = format!("Unknown window: {id}");
            return false;
        };
        if index == self.active_window {
            self.return_to_editor_after_switch();
            return true;
        }
        self.repair_window_buffers();
        let target = self.windows[index].clone();
        let slot = self
            .buffer_ids
            .iter()
            .position(|id| *id == target.buffer_id)
            .expect("window references an open buffer");
        // take_current/activate normally update the selected window. A focus
        // transfer restores a different view after moving canonical ownership.
        self.suppress_window_sync = true;
        self.switch_buffer_internal(slot, false);
        self.suppress_window_sync = false;
        self.active_window = index;
        self.doc.row = target.row.min(self.doc.lines.len() - 1);
        self.doc.col = target.col.min(self.doc.line().len());
        self.scroll_row = target.scroll_row.min(self.doc.row);
        self.scroll_col = target.scroll_col;
        self.reset_window_input();
        self.save_active_window();
        self.invalidate_window_view();
        self.message = format!(
            "Window {}/{}: {}",
            index + 1,
            self.windows.len(),
            self.active_name()
        );
        true
    }

    pub(super) fn window_cycle(&mut self, forward: bool) {
        let count = self.windows.len();
        let index = if forward {
            (self.active_window + 1) % count
        } else {
            (self.active_window + count - 1) % count
        };
        self.window_focus(self.windows[index].id);
    }

    pub(super) fn window_direction(&mut self, axis: Axis, forward: bool) {
        let layout = self.current_layout();
        if layout.len() == 1 {
            return;
        }
        let here = layout[self.active_window];
        let other = if axis == Columns { Rows } else { Columns };
        let gap = usize::from(axis == Columns);
        let overlap = |pane: &PaneRect| {
            let end = |r: PaneRect| r.start(other) + r.span(other);
            end(here)
                .min(end(*pane))
                .saturating_sub(here.start(other).max(pane.start(other)))
        };
        let target = layout
            .iter()
            .filter(|pane| {
                let (before, after) = if forward {
                    (here, **pane)
                } else {
                    (**pane, here)
                };
                before.start(axis) + before.span(axis) + gap == after.start(axis)
                    && overlap(pane) > 0
            })
            .max_by_key(|pane| overlap(pane));
        if let Some(target) = target {
            self.window_focus(self.windows[target.window].id);
        }
    }

    pub(super) fn current_layout(&self) -> Vec<PaneRect> {
        let (cols, rows) = self
            .screen
            .size
            .or_else(|| terminal::size().ok())
            .unwrap_or((120, 30));
        let cols = cols as usize;
        let sidebar = tree_sidebar_width(cols, self.tree.as_ref().is_some_and(|tree| tree.visible));
        self.layout_at(cols, sidebar, rows)
    }

    #[cfg(test)]
    pub(super) fn window_layout(&self, columns: usize, sidebar_width: usize) -> Vec<PaneRect> {
        self.layout_at(
            columns,
            sidebar_width,
            self.screen.size.map_or(30, |size| size.1),
        )
    }

    pub(super) fn layout_at(
        &self,
        columns: usize,
        sidebar_width: usize,
        rows: u16,
    ) -> Vec<PaneRect> {
        let root = PaneRect {
            window: self.active_window,
            x: sidebar_width,
            y: 0,
            width: columns.saturating_sub(sidebar_width),
            height: rows.saturating_sub(1) as usize,
        };
        if self.window_zoomed
            || root.width < self.layout.minimum(Columns)
            || root.height < self.layout.minimum(Rows)
        {
            return vec![root];
        }
        let mut panes = Vec::with_capacity(self.windows.len());
        self.layout.place(root, &mut panes);
        panes
    }

    pub(super) fn window_split(&mut self) -> bool {
        self.split_axis(Columns)
    }

    pub(super) fn split_axis(&mut self, axis: Axis) -> bool {
        self.split_positioned(axis, false)
    }

    pub(super) fn split_positioned(&mut self, axis: Axis, before: bool) -> bool {
        if self.windows.len() >= MAX_WINDOWS {
            self.message = format!("At most {MAX_WINDOWS} windows can be open");
            return false;
        }
        self.window_zoomed = false;
        let layout = self.current_layout();
        let minimum = 2 * Layout::Leaf.minimum(axis) + usize::from(axis == Columns);
        if layout.len() != self.windows.len() || layout[self.active_window].span(axis) < minimum {
            self.message = if axis == Columns {
                "Not enough width to split this window (need at least 41 columns)"
            } else {
                "Not enough height to split this window (need at least 6 rows)"
            }
            .into();
            return false;
        }
        self.save_active_window();
        self.layout.split(self.active_window, axis);
        let mut next = self.windows[self.active_window].clone();
        next.id = self.next_window_id;
        self.next_window_id += 1;
        let id = next.id;
        self.windows
            .insert(self.active_window + usize::from(!before), next);
        if before {
            self.active_window += 1;
        }
        self.window_focus(id);
        true
    }

    pub(super) fn window_close(&mut self) -> bool {
        self.window_close_id(self.active_window_id())
    }

    pub(super) fn window_close_id(&mut self, id: u64) -> bool {
        let Some(index) = self.windows.iter().position(|window| window.id == id) else {
            self.message = format!("Unknown window: {id}");
            return false;
        };
        if self.windows.len() == 1 {
            self.message = "Cannot close the last window; use :q to quit".into();
            return false;
        }
        self.save_active_window();
        if index == self.active_window {
            let next = if index + 1 < self.windows.len() {
                index + 1
            } else {
                index - 1
            };
            self.window_focus(self.windows[next].id);
        }
        self.window_zoomed = false;
        self.layout.remove(index);
        self.windows.remove(index);
        if self.active_window > index {
            self.active_window -= 1;
        }
        self.invalidate_window_view();
        self.message = "Window closed; its buffer remains open".into();
        true
    }

    pub(super) fn window_swap(&mut self) {
        if self.windows.len() < 2 {
            self.message = "Open a split before swapping".into();
            return;
        }
        let here = self.active_window;
        let other = if here + 1 < self.windows.len() {
            here + 1
        } else {
            here - 1
        };
        self.save_active_window();
        // Window identities and viewports move together. Layout spans stay in place.
        let weights = (self.windows[here].weight, self.windows[other].weight);
        self.windows.swap(here, other);
        self.windows[here].weight = weights.0;
        self.windows[other].weight = weights.1;
        self.active_window = other;
        self.window_zoomed = false;
        self.invalidate_window_view();
        self.screen.window_render.invalidate_all();
        self.message = format!("Swapped windows {} and {}", here + 1, other + 1);
    }

    pub(super) fn window_zoom(&mut self) {
        if self.windows.len() < 2 {
            self.message = "Open a split before zooming".into();
            return;
        }
        self.window_zoomed = !self.window_zoomed;
        self.message.clear();
        self.invalidate_window_view();
    }

    pub(super) fn window_only(&mut self) {
        self.window_only_id(self.active_window_id());
    }

    pub(super) fn window_only_id(&mut self, id: u64) -> bool {
        if !self.window_focus(id) {
            return false;
        }
        self.save_active_window();
        let mut window = self.windows[self.active_window].clone();
        window.weight = 1;
        self.window_zoomed = false;
        self.layout = Layout::Leaf;
        self.windows = vec![window];
        self.active_window = 0;
        self.invalidate_window_view();
        self.message = "Only this window; other buffers remain open".into();
        true
    }

    pub(super) fn window_equalize(&mut self) {
        self.window_zoomed = false;
        self.layout.equalize();
        for window in &mut self.windows {
            window.weight = 1;
        }
        self.invalidate_window_view();
    }

    pub(super) fn window_resize(&mut self, delta: isize) {
        self.resize_axis(Columns, delta);
    }

    pub(super) fn resize_axis(&mut self, axis: Axis, delta: isize) {
        self.window_zoomed = false;
        let panes = self.current_layout();
        if panes.len() != self.windows.len()
            || !self.layout.resize(self.active_window, &panes, axis, delta)
        {
            self.message = "No visible split to resize in this direction".into();
            return;
        }
        for pane in self.current_layout() {
            self.windows[pane.window].weight = pane.span(axis) as u32;
        }
        self.invalidate_window_view();
    }
}
