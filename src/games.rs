//! Mini-game engines for Snake and 2048 with eye-tracking anchors and leaderboard hooks.

use std::collections::VecDeque;

pub const SNAKE_COLS: usize = 12;
pub const SNAKE_ROWS: usize = 12;

/// Cardinal movement direction shared by Snake and 2048.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridDir {
    Up = 0,
    Right = 1,
    Down = 2,
    Left = 3,
}

impl GridDir {
    fn is_opposite(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Up, Self::Down)
                | (Self::Down, Self::Up)
                | (Self::Left, Self::Right)
                | (Self::Right, Self::Left)
        )
    }
}

/// Summary returned once when a Snake run ends.
#[derive(Debug, Clone, Copy)]
pub struct SnakeSummary {
    pub score: u32,
    pub apples: u32,
}

/// Smooth 12x12 grid Snake mini-game.
#[derive(Debug, Clone)]
pub struct SnakeGame {
    pub active: bool,
    pub game_over: bool,
    pub body: VecDeque<(u8, u8)>,
    pub dir: GridDir,
    pending_dir: Option<GridDir>,
    pub food: (u8, u8),
    pub food_golden: bool,
    pub score: u32,
    pub apples: u32,
    step_accum: f32,
    prng: u32,
}

impl Default for SnakeGame {
    fn default() -> Self {
        let mut s = Self {
            active: false,
            game_over: false,
            body: VecDeque::new(),
            dir: GridDir::Right,
            pending_dir: None,
            food: (8, 6),
            food_golden: false,
            score: 0,
            apples: 0,
            step_accum: 0.0,
            prng: 0x51A4_E123,
        };
        s.init_board();
        s
    }
}

impl SnakeGame {
    fn init_board(&mut self) {
        self.body.clear();
        self.body.push_back((5, 6));
        self.body.push_back((4, 6));
        self.body.push_back((3, 6));
        self.dir = GridDir::Right;
        self.pending_dir = None;
        self.score = 0;
        self.apples = 0;
        self.step_accum = 0.0;
        self.spawn_food();
    }

    pub fn start(&mut self) {
        self.init_board();
        self.active = true;
        self.game_over = false;
    }

    pub fn stop(&mut self) {
        self.active = false;
    }

    /// Queues a direction turn (starts automatically if idle or after game over).
    pub fn set_dir(&mut self, next: GridDir) {
        if !self.active || self.game_over {
            self.start();
        }
        let ref_dir = self.pending_dir.unwrap_or(self.dir);
        if !next.is_opposite(ref_dir) {
            self.pending_dir = Some(next);
        }
    }

    /// Returns normalized `(-1..1, -1..1)` snake head offset for Koko eye tracking.
    pub fn head_norm_xy(&self) -> (f32, f32) {
        let Some(&(hx, hy)) = self.body.front() else {
            return (0.0, 0.0);
        };
        let nx = ((hx as f32 + 0.5) / SNAKE_COLS as f32) * 2.0 - 1.0;
        let ny = ((hy as f32 + 0.5) / SNAKE_ROWS as f32) * 2.0 - 1.0;
        (nx.clamp(-1.0, 1.0), ny.clamp(-1.0, 1.0))
    }

    pub fn step(&mut self, dt: f32) -> Option<SnakeSummary> {
        if !self.active || self.game_over {
            return None;
        }
        self.step_accum += dt.min(0.06);
        let interval = (0.160 - (self.apples as f32 * 0.004)).clamp(0.085, 0.160);
        if self.step_accum < interval {
            return None;
        }
        self.step_accum -= interval;

        if let Some(next) = self.pending_dir.take() {
            if !next.is_opposite(self.dir) {
                self.dir = next;
            }
        }

        let Some(&(hx, hy)) = self.body.front() else {
            return None;
        };
        let (nx, ny) = match self.dir {
            GridDir::Up => (hx as i32, hy as i32 - 1),
            GridDir::Right => (hx as i32 + 1, hy as i32),
            GridDir::Down => (hx as i32, hy as i32 + 1),
            GridDir::Left => (hx as i32 - 1, hy as i32),
        };
        if nx < 0 || nx >= SNAKE_COLS as i32 || ny < 0 || ny >= SNAKE_ROWS as i32 {
            self.active = false;
            self.game_over = true;
            return Some(SnakeSummary {
                score: self.score,
                apples: self.apples,
            });
        }
        let head = (nx as u8, ny as u8);
        let will_eat = head == self.food;
        // Tail vacates its cell on non-eating steps, so moving into the tail tip is legal.
        let hit_len = if will_eat {
            self.body.len()
        } else {
            self.body.len().saturating_sub(1)
        };
        if self.body.iter().take(hit_len).any(|&seg| seg == head) {
            self.active = false;
            self.game_over = true;
            return Some(SnakeSummary {
                score: self.score,
                apples: self.apples,
            });
        }

        self.body.push_front(head);
        if will_eat {
            self.apples += 1;
            self.score = self.score.saturating_add(if self.food_golden { 25 } else { 10 });
            self.spawn_food();
        } else {
            self.body.pop_back();
        }
        None
    }

    fn spawn_food(&mut self) {
        let mut free = Vec::with_capacity(SNAKE_COLS * SNAKE_ROWS);
        for y in 0..SNAKE_ROWS as u8 {
            for x in 0..SNAKE_COLS as u8 {
                if !self.body.iter().any(|&seg| seg == (x, y)) {
                    free.push((x, y));
                }
            }
        }
        if free.is_empty() {
            self.active = false;
            self.game_over = true;
            return;
        }
        let idx = (self.next_rand() as usize) % free.len();
        self.food = free[idx];
        self.food_golden = (self.next_rand() % 5) == 0;
    }

    fn next_rand(&mut self) -> u32 {
        let mut x = self.prng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.prng = x;
        x
    }
}

/// Outcome metadata from a 2048 slide move.
#[derive(Debug, Clone, Copy, Default)]
pub struct SlideResult {
    pub moved: bool,
    pub merged_max: u16,
    pub newly_won_2048: bool,
    pub game_over: bool,
}

/// Classic 4x4 sliding tile puzzle (`2048`).
#[derive(Debug, Clone)]
pub struct Game2048 {
    pub grid: [u16; 16],
    pub score: u32,
    pub max_tile: u16,
    pub won_2048: bool,
    pub game_over: bool,
    pub last_merged_cell: Option<usize>,
    prng: u32,
}

impl Default for Game2048 {
    fn default() -> Self {
        let mut g = Self {
            grid: [0; 16],
            score: 0,
            max_tile: 0,
            won_2048: false,
            game_over: false,
            last_merged_cell: None,
            prng: 0x2048_CAFE,
        };
        g.reset();
        g
    }
}

impl Game2048 {
    pub fn reset(&mut self) {
        self.grid = [0; 16];
        self.score = 0;
        self.max_tile = 0;
        self.won_2048 = false;
        self.game_over = false;
        self.last_merged_cell = None;
        self.spawn_tile();
        self.spawn_tile();
        self.refresh_max();
    }

    /// Returns normalized `(-1..1, -1..1)` of the last merged (or highest) tile for pet eye tracking.
    pub fn focus_norm_xy(&self) -> (f32, f32) {
        let idx = self.last_merged_cell.unwrap_or_else(|| {
            self.grid
                .iter()
                .enumerate()
                .max_by_key(|&(_, v)| *v)
                .map(|(i, _)| i)
                .unwrap_or(0)
        });
        let c = (idx % 4) as f32;
        let r = (idx / 4) as f32;
        (((c + 0.5) / 4.0) * 2.0 - 1.0, ((r + 0.5) / 4.0) * 2.0 - 1.0)
    }

    pub fn slide(&mut self, dir: GridDir) -> SlideResult {
        if self.game_over {
            return SlideResult::default();
        }
        let mut res = SlideResult::default();
        self.last_merged_cell = None;

        for line_idx in 0..4usize {
            let indices = line_indices(dir, line_idx);
            let old = [
                self.grid[indices[0]],
                self.grid[indices[1]],
                self.grid[indices[2]],
                self.grid[indices[3]],
            ];
            let (new_vals, gained, merged_max, merged_pos) = merge_line(old);
            if new_vals != old {
                res.moved = true;
                self.score = self.score.saturating_add(gained);
                if merged_max > res.merged_max {
                    res.merged_max = merged_max;
                }
                if let Some(pos) = merged_pos {
                    self.last_merged_cell = Some(indices[pos]);
                }
                for (k, &cell) in indices.iter().enumerate() {
                    self.grid[cell] = new_vals[k];
                }
            }
        }

        if res.moved {
            self.spawn_tile();
            self.refresh_max();
            if self.max_tile >= 2048 && !self.won_2048 {
                self.won_2048 = true;
                res.newly_won_2048 = true;
            }
            if !self.has_moves() {
                self.game_over = true;
                res.game_over = true;
            }
        }
        res
    }

    fn refresh_max(&mut self) {
        self.max_tile = self.grid.into_iter().max().unwrap_or(0);
    }

    fn spawn_tile(&mut self) {
        let mut empties = [0usize; 16];
        let mut count = 0usize;
        for (i, &val) in self.grid.iter().enumerate() {
            if val == 0 {
                empties[count] = i;
                count += 1;
            }
        }
        if count == 0 {
            return;
        }
        let pick = empties[(self.next_rand() as usize) % count];
        let val = if (self.next_rand() % 10) == 0 { 4 } else { 2 };
        self.grid[pick] = val;
    }

    fn has_moves(&self) -> bool {
        for r in 0..4 {
            for c in 0..4 {
                let v = self.grid[r * 4 + c];
                if v == 0 {
                    return true;
                }
                if r + 1 < 4 && self.grid[(r + 1) * 4 + c] == v {
                    return true;
                }
                if c + 1 < 4 && self.grid[r * 4 + c + 1] == v {
                    return true;
                }
            }
        }
        false
    }

    fn next_rand(&mut self) -> u32 {
        let mut x = self.prng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.prng = x;
        x
    }
}

fn line_indices(dir: GridDir, i: usize) -> [usize; 4] {
    match dir {
        GridDir::Left => [i * 4, i * 4 + 1, i * 4 + 2, i * 4 + 3],
        GridDir::Right => [i * 4 + 3, i * 4 + 2, i * 4 + 1, i * 4],
        GridDir::Up => [i, 4 + i, 8 + i, 12 + i],
        GridDir::Down => [12 + i, 8 + i, 4 + i, i],
    }
}

fn merge_line(line: [u16; 4]) -> ([u16; 4], u32, u16, Option<usize>) {
    let mut compact = [0u16; 4];
    let mut n = 0usize;
    for v in line {
        if v != 0 {
            compact[n] = v;
            n += 1;
        }
    }

    let mut out = [0u16; 4];
    let mut o = 0usize;
    let mut i = 0usize;
    let mut gained = 0u32;
    let mut merged_max = 0u16;
    let mut merged_pos = None;
    while i < n {
        if i + 1 < n && compact[i] == compact[i + 1] {
            let val = compact[i].saturating_mul(2);
            out[o] = val;
            gained = gained.saturating_add(val as u32);
            if val > merged_max {
                merged_max = val;
            }
            merged_pos = Some(o);
            i += 2;
        } else {
            out[o] = compact[i];
            i += 1;
        }
        o += 1;
    }
    (out, gained, merged_max, merged_pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snake_grows_on_food_and_detects_wall_crash() {
        let mut s = SnakeGame::default();
        s.start();
        s.food = (6, 6);
        s.food_golden = false;
        for _ in 0..3 {
            assert!(s.step(0.06).is_none());
        }
        assert_eq!(s.apples, 1);
        assert_eq!(s.score, 10);
        assert_eq!(s.body.len(), 4);

        let mut summary = None;
        for _ in 0..40 {
            if let Some(res) = s.step(0.06) {
                summary = Some(res);
                break;
            }
        }
        let end = summary.expect("snake must collide with right wall");
        assert!(end.score >= 10);
        assert!(s.game_over);
    }

    #[test]
    fn game2048_merges_pairs_once_per_slide() {
        let (out, gained, max_m, _) = merge_line([2, 2, 2, 2]);
        assert_eq!(out, [4, 4, 0, 0]);
        assert_eq!(gained, 8);
        assert_eq!(max_m, 4);

        let mut g = Game2048::default();
        g.grid = [
            2, 2, 0, 0,
            0, 0, 0, 0,
            0, 0, 0, 0,
            0, 0, 0, 0,
        ];
        g.score = 0;
        let res = g.slide(GridDir::Left);
        assert!(res.moved);
        assert_eq!(g.grid[0], 4);
        assert_eq!(g.score, 4);
    }
}
