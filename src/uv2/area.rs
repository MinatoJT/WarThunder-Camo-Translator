use super::{Bounds, MIN_DOUBLE_AREA, PairHit, Point2, Surface, double_area, scale_camo_uv};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

const SIDE: usize = 1024;
const WORD_BITS: usize = u64::BITS as usize;

pub(super) fn estimate(
    surfaces: &[Surface],
    scale: u16,
    hits: &BTreeMap<[usize; 2], PairHit>,
) -> Vec<f64> {
    let mut crops = HashMap::<usize, (Bounds, bool)>::new();
    for (&blocks, hit) in hits {
        for block in blocks {
            let (bounds, self_overlap) = crops.entry(block).or_insert((Bounds::EMPTY, false));
            bounds.include(hit.bounds);
            *self_overlap |= blocks[0] == blocks[1];
        }
    }
    let mut masks: HashMap<_, _> = crops
        .into_iter()
        .map(|(id, (bounds, self_overlap))| (id, Mask::new(bounds, self_overlap)))
        .collect();
    for face in surfaces {
        if let Some(mask) = masks.get_mut(&face.block) {
            let uv = scale_camo_uv(face.uv, scale).map(|p| p.map(f64::from));
            if double_area(uv).abs() > MIN_DOUBLE_AREA {
                mask.paint(uv);
            }
        }
    }
    hits.iter()
        .map(|(&[a, b], hit)| {
            let samples = if a == b {
                masks[&a].self_overlap()
            } else {
                masks[&a].intersection(&masks[&b])
            };
            let measured = samples as f64 / (SIDE * SIDE) as f64;
            // A subpixel intersection can miss the grid. The largest exact
            // intersection is a lower bound on the complete geometric area.
            let lower_bound = hit
                .samples
                .iter()
                .flatten()
                .map(|sample| sample.area * 0.5)
                .fold(0.0_f64, f64::max);
            measured.max(lower_bound.min(1.0))
        })
        .collect()
}

struct Mask {
    columns: Range<usize>,
    rows: Range<usize>,
    words: Range<usize>,
    coverage: Vec<u64>,
    repeated: Option<Vec<u64>>,
}

impl Mask {
    fn new(bounds: Bounds, self_overlap: bool) -> Self {
        let limit = |value| first_sample(value).clamp(0, SIDE as i32) as usize;
        let columns = limit(bounds.min[0])..limit(bounds.max[0]);
        let rows = limit(bounds.min[1])..limit(bounds.max[1]);
        let words = columns.start / WORD_BITS..columns.end.div_ceil(WORD_BITS);
        let size = rows.len() * words.len();
        Self {
            columns,
            rows,
            words,
            coverage: vec![0; size],
            repeated: self_overlap.then(|| vec![0; size]),
        }
    }

    fn paint(&mut self, points: [Point2; 3]) {
        if self.columns.is_empty() || self.rows.is_empty() {
            return;
        }
        let bounds = Bounds::from_points(&points);
        let edges = [
            [points[0], points[1]],
            [points[1], points[2]],
            [points[2], points[0]],
        ]
        .map(|[a, b]| if a[1] <= b[1] { [a, b] } else { [b, a] });
        for row in first_sample(bounds.min[1])..first_sample(bounds.max[1]) {
            let wrapped_row = row.rem_euclid(SIDE as i32) as usize;
            if !self.rows.contains(&wrapped_row) {
                continue;
            }
            let y = (f64::from(row) + 0.5) / SIDE as f64;
            let mut left = f64::INFINITY;
            let mut right = f64::NEG_INFINITY;
            for [[ax, ay], [bx, by]] in edges {
                if ay <= y && y < by {
                    let x = ax + (bx - ax) * ((y - ay) / (by - ay));
                    left = left.min(x);
                    right = right.max(x);
                }
            }
            if left < right {
                let start = first_sample(left);
                let end = first_sample(right);
                self.wrapped_span(wrapped_row, start, (end - start) as usize);
            }
        }
    }

    fn wrapped_span(&mut self, row: usize, start: i32, count: usize) {
        let mut remaining = count;
        if remaining >= SIDE {
            self.span(row, 0..SIDE);
            if self.repeated.is_none() {
                return;
            }
            remaining -= SIDE;
            if remaining >= SIDE {
                self.span(row, 0..SIDE);
                return;
            }
        }
        let start = start.rem_euclid(SIDE as i32) as usize;
        let end = start + remaining;
        self.span(row, start..end.min(SIDE));
        if end > SIDE {
            self.span(row, 0..end - SIDE);
        }
    }

    fn span(&mut self, row: usize, columns: Range<usize>) {
        let start = columns.start.max(self.columns.start);
        let end = columns.end.min(self.columns.end);
        if start >= end {
            return;
        }
        let row_offset = (row - self.rows.start) * self.words.len();
        for word in start / WORD_BITS..=(end - 1) / WORD_BITS {
            let base = word * WORD_BITS;
            let lo = start.saturating_sub(base);
            let hi = (end - base).min(WORD_BITS);
            let bits = (u64::MAX << lo) & (u64::MAX >> (WORD_BITS - hi));
            let index = row_offset + word - self.words.start;
            if let Some(repeated) = &mut self.repeated {
                repeated[index] |= self.coverage[index] & bits;
            }
            self.coverage[index] |= bits;
        }
    }

    fn self_overlap(&self) -> usize {
        self.repeated
            .iter()
            .flatten()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    fn intersection(&self, other: &Self) -> usize {
        let columns = self.words.start.max(other.words.start)..self.words.end.min(other.words.end);
        let rows = self.rows.start.max(other.rows.start)..self.rows.end.min(other.rows.end);
        let mut count = 0;
        for y in rows {
            let a = (y - self.rows.start) * self.words.len();
            let b = (y - other.rows.start) * other.words.len();
            for x in columns.clone() {
                let shared = self.coverage[a + x - self.words.start]
                    & other.coverage[b + x - other.words.start];
                count += shared.count_ones() as usize;
            }
        }
        count
    }
}

// Half-open spans make a shared boundary belong to just one side.
fn first_sample(value: f64) -> i32 {
    (value * SIDE as f64 - 0.5).ceil() as i32
}
