//! Clipped, merged damage rectangles for partial-frame software rendering.

/// Pixel edges: the right and bottom are past the rectangle. Reversed or equal edges are
/// empty. Negative and off-frame coordinates are allowed until clipped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    /// Width in pixels, clamped to zero for empty rectangles.
    pub const fn width(self) -> i32 {
        if self.right > self.left {
            self.right.saturating_sub(self.left)
        } else {
            0
        }
    }

    /// Height in pixels, clamped to zero for empty rectangles.
    pub const fn height(self) -> i32 {
        if self.bottom > self.top {
            self.bottom.saturating_sub(self.top)
        } else {
            0
        }
    }

    /// Whether two rectangles share at least one pixel.
    pub const fn intersects(self, other: Self) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }

    pub fn intersection(self, bounds: Self) -> Option<Self> {
        let r = Self::new(
            self.left.max(bounds.left),
            self.top.max(bounds.top),
            self.right.min(bounds.right),
            self.bottom.min(bounds.bottom),
        );
        (!r.is_empty()).then_some(r)
    }

    /// The smallest rectangle round two non-empty rectangles; an empty one contributes nothing.
    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self::new(
            self.left.min(other.left),
            self.top.min(other.top),
            self.right.max(other.right),
            self.bottom.max(other.bottom),
        )
    }

    pub(crate) fn pixmap(p: &crate::tiny_skia::Pixmap) -> Self {
        // tiny-skia limits each dimension to a positive i32.
        Self::new(0, 0, p.width() as i32, p.height() as i32)
    }

    pub(crate) fn placed(p: &crate::tiny_skia::Pixmap, at: (i32, i32)) -> Self {
        Self::new(
            at.0,
            at.1,
            at.0.saturating_add(p.width() as i32),
            at.1.saturating_add(p.height() as i32),
        )
    }

    fn near(self, other: Self, gap: u32) -> bool {
        let gap = i64::from(gap);
        i64::from(self.left) < i64::from(other.right) + gap
            && i64::from(other.left) < i64::from(self.right) + gap
            && i64::from(self.top) < i64::from(other.bottom) + gap
            && i64::from(other.top) < i64::from(self.bottom) + gap
    }
}

/// Changes kept in insertion order until `merge`, or eagerly merged with an inclusive gap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Damage {
    rects: Vec<Rect>,
    eager_gap: Option<u32>,
}

impl Damage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a damage set that eagerly merges each incoming rectangle within `gap` pixels
    /// (inclusive) and appends the union last.
    pub fn with_eager_merging(gap: u32) -> Self {
        Self {
            eager_gap: Some(gap),
            ..Self::default()
        }
    }

    pub fn full(bounds: Rect) -> Self {
        let mut d = Self::new();
        d.add(bounds);
        d
    }

    pub fn rects(&self) -> &[Rect] {
        &self.rects
    }
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }
    pub fn clear(&mut self) {
        self.rects.clear();
    }

    /// Reserve capacity for at least `additional` rectangles so per-frame updates avoid
    /// heap allocations.
    pub fn reserve(&mut self, additional: usize) {
        self.rects.reserve(additional);
    }

    pub fn add(&mut self, rect: Rect) {
        if !rect.is_empty() {
            let mut rect = rect;
            if let Some(gap) = self.eager_gap {
                let mut i = 0;
                while i < self.rects.len() {
                    let a = self.rects[i];
                    let g = i64::from(gap);
                    if i64::from(a.left) <= i64::from(rect.right) + g
                        && i64::from(rect.left) <= i64::from(a.right) + g
                        && i64::from(a.top) <= i64::from(rect.bottom) + g
                        && i64::from(rect.top) <= i64::from(a.bottom) + g
                    {
                        rect = rect.union(self.rects.swap_remove(i));
                        i = 0;
                    } else {
                        i += 1;
                    }
                }
            }
            self.rects.push(rect);
        }
    }

    /// Clip before merging (R58). Prefer this to adding off-component changes then clipping
    /// their bounding box: that box may already have swallowed the space between changes.
    pub fn add_clipped(&mut self, rect: Rect, bounds: Rect) {
        if let Some(rect) = rect.intersection(bounds) {
            self.add(rect);
        }
    }

    pub fn clipped(&self, bounds: Rect) -> Self {
        let mut d = Self {
            rects: Vec::with_capacity(self.rects.len()),
            eager_gap: self.eager_gap,
        };
        self.clip_into(bounds, &mut d);
        d
    }

    /// Zero-allocation version of [`Self::clipped`], reusing `out`'s storage.
    pub fn clip_into(&self, bounds: Rect, out: &mut Self) {
        out.rects.clear();
        out.eager_gap = self.eager_gap;
        for &r in &self.rects {
            out.add_clipped(r, bounds);
        }
    }

    /// Expand this damage set to include every element in `elements` (clipped to `bounds`)
    /// whose footprint intersects current damage, repeating transitively until convergence
    /// without inflating into oversized bounding boxes.
    ///
    /// Performs zero heap allocations when `self` already has capacity for the added elements.
    pub fn propagate(&mut self, elements: &[Rect], bounds: Rect) {
        if self.rects.is_empty() || elements.is_empty() || bounds.is_empty() {
            return;
        }
        let mut scan_from = 0usize;
        while scan_from < self.rects.len() {
            let scan_end = self.rects.len();
            for &elem in elements {
                let Some(clipped) = elem.intersection(bounds) else {
                    continue;
                };
                let touches_new = self.rects[scan_from..scan_end]
                    .iter()
                    .any(|&d| d.intersects(clipped));
                if !touches_new {
                    continue;
                }
                let already_covered = self.rects.iter().any(|&d| {
                    d.left <= clipped.left
                        && d.top <= clipped.top
                        && d.right >= clipped.right
                        && d.bottom >= clipped.bottom
                });
                if !already_covered {
                    self.rects.push(clipped);
                }
            }
            scan_from = scan_end;
        }
    }

    /// Also join changes within `gap` pixels, and use one bounding box beyond `maximum`
    /// places (zero means one). These are the caller's cost choices, not panel dimensions.
    pub fn merge(&mut self, gap: u32, maximum: usize) {
        self.join(gap);
        if self.rects.len() > maximum.max(1)
            && let Some(all) = self.rects.iter().copied().reduce(Rect::union)
        {
            self.rects.clear();
            self.rects.push(all);
        }
    }

    fn join(&mut self, gap: u32) {
        'again: loop {
            for i in 0..self.rects.len() {
                for j in i + 1..self.rects.len() {
                    if self.rects[i].near(self.rects[j], gap) {
                        self.rects[i] = self.rects[i].union(self.rects[j]);
                        self.rects.swap_remove(j);
                        continue 'again;
                    }
                }
            }
            break;
        }
    }

    /// Damage for a window buffer (R58, R59): partial work only when it contains the complete
    /// last frame, its age is one and changes are known. The adapter passes `complete = false`
    /// after creation, resizing, a failed present or a host repaint. It records success only
    /// after presentation succeeds. No softbuffer or window types are needed here.
    pub fn for_buffer(bounds: Rect, changes: Option<&Self>, age: u8, complete: bool) -> Self {
        let mut out = Self::new();
        Self::for_buffer_into(bounds, changes, age, complete, &mut out);
        out
    }

    /// Zero-allocation version of [`Self::for_buffer`], reusing `out`'s storage.
    pub fn for_buffer_into(
        bounds: Rect,
        changes: Option<&Self>,
        age: u8,
        complete: bool,
        out: &mut Self,
    ) {
        match changes {
            Some(d) if age == 1 && complete => d.clip_into(bounds, out),
            _ => {
                out.rects.clear();
                out.eager_gap = None;
                out.add(bounds);
            }
        }
    }
}
