//! Complete legal Chess engine and fast alpha-beta AI opponent (`Chess vs Koko`).

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChessKind {
    Pawn,
    Knight,
    Bishop,
    Rook,
    Queen,
    King,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChessPiece {
    pub kind: ChessKind,
    pub white: bool,
}

impl ChessPiece {
    /// Returns high-contrast solid Unicode chess symbol.
    pub fn symbol(self) -> &'static str {
        match self.kind {
            ChessKind::King => "\u{265A}",
            ChessKind::Queen => "\u{265B}",
            ChessKind::Rook => "\u{265C}",
            ChessKind::Bishop => "\u{265D}",
            ChessKind::Knight => "\u{265E}",
            ChessKind::Pawn => "\u{265F}",
        }
    }

    fn value(self) -> i32 {
        match self.kind {
            ChessKind::Pawn => 100,
            ChessKind::Knight => 320,
            ChessKind::Bishop => 330,
            ChessKind::Rook => 500,
            ChessKind::Queen => 900,
            ChessKind::King => 20_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChessMove {
    pub from: u8,
    pub to: u8,
    pub promo: Option<ChessKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChessOutcome {
    WhiteWins,
    BlackWins,
    Draw,
}

#[derive(Debug, Clone)]
struct Position {
    board: [Option<ChessPiece>; 64],
    white_turn: bool,
    castling: [bool; 4], // [w_k, w_q, b_k, b_q]
    en_passant: Option<u8>,
}

impl Position {
    fn initial() -> Self {
        let mut board = [None; 64];
        let back = [
            ChessKind::Rook,
            ChessKind::Knight,
            ChessKind::Bishop,
            ChessKind::Queen,
            ChessKind::King,
            ChessKind::Bishop,
            ChessKind::Knight,
            ChessKind::Rook,
        ];
        for (c, &k) in back.iter().enumerate() {
            board[c] = Some(ChessPiece { kind: k, white: false });
            board[8 + c] = Some(ChessPiece { kind: ChessKind::Pawn, white: false });
            board[48 + c] = Some(ChessPiece { kind: ChessKind::Pawn, white: true });
            board[56 + c] = Some(ChessPiece { kind: k, white: true });
        }
        Self {
            board,
            white_turn: true,
            castling: [true; 4],
            en_passant: None,
        }
    }

    fn king_sq(&self, white: bool) -> Option<usize> {
        self.board
            .iter()
            .position(|p| matches!(p, Some(pc) if pc.white == white && pc.kind == ChessKind::King))
    }

    fn is_square_attacked(&self, sq: usize, by_white: bool) -> bool {
        let r = (sq / 8) as i32;
        let c = (sq % 8) as i32;

        // Pawn attacks
        let pawn_row = if by_white { r + 1 } else { r - 1 };
        if (0..8).contains(&pawn_row) {
            for dc in [-1, 1] {
                let pc = c + dc;
                if (0..8).contains(&pc) {
                    if let Some(p) = self.board[(pawn_row * 8 + pc) as usize] {
                        if p.white == by_white && p.kind == ChessKind::Pawn {
                            return true;
                        }
                    }
                }
            }
        }

        // Knight attacks
        for (dr, dc) in [
            (-2, -1), (-2, 1), (-1, -2), (-1, 2),
            (1, -2), (1, 2), (2, -1), (2, 1),
        ] {
            let nr = r + dr;
            let nc = c + dc;
            if (0..8).contains(&nr) && (0..8).contains(&nc) {
                if let Some(p) = self.board[(nr * 8 + nc) as usize] {
                    if p.white == by_white && p.kind == ChessKind::Knight {
                        return true;
                    }
                }
            }
        }

        // King proximity
        for dr in -1..=1 {
            for dc in -1..=1 {
                if dr == 0 && dc == 0 {
                    continue;
                }
                let nr = r + dr;
                let nc = c + dc;
                if (0..8).contains(&nr) && (0..8).contains(&nc) {
                    if let Some(p) = self.board[(nr * 8 + nc) as usize] {
                        if p.white == by_white && p.kind == ChessKind::King {
                            return true;
                        }
                    }
                }
            }
        }

        // Orthogonal rays (Rook / Queen)
        for (dr, dc) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let mut nr = r + dr;
            let mut nc = c + dc;
            while (0..8).contains(&nr) && (0..8).contains(&nc) {
                if let Some(p) = self.board[(nr * 8 + nc) as usize] {
                    if p.white == by_white && matches!(p.kind, ChessKind::Rook | ChessKind::Queen) {
                        return true;
                    }
                    break;
                }
                nr += dr;
                nc += dc;
            }
        }

        // Diagonal rays (Bishop / Queen)
        for (dr, dc) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
            let mut nr = r + dr;
            let mut nc = c + dc;
            while (0..8).contains(&nr) && (0..8).contains(&nc) {
                if let Some(p) = self.board[(nr * 8 + nc) as usize] {
                    if p.white == by_white && matches!(p.kind, ChessKind::Bishop | ChessKind::Queen) {
                        return true;
                    }
                    break;
                }
                nr += dr;
                nc += dc;
            }
        }

        false
    }

    fn in_check(&self, white: bool) -> bool {
        self.king_sq(white)
            .is_some_and(|ksq| self.is_square_attacked(ksq, !white))
    }

    fn apply_move(&self, mv: ChessMove) -> Self {
        let mut next = self.clone();
        let from = mv.from as usize;
        let to = mv.to as usize;
        let Some(mut pc) = next.board[from] else {
            return next;
        };

        // En passant capture
        if pc.kind == ChessKind::Pawn && Some(mv.to) == self.en_passant && self.board[to].is_none() {
            let cap_row = if pc.white { to / 8 + 1 } else { to / 8 - 1 };
            next.board[cap_row * 8 + (to % 8)] = None;
        }

        // Castling rook shift
        if pc.kind == ChessKind::King && from.abs_diff(to) == 2 {
            let row = from / 8;
            if to % 8 == 6 {
                next.board[row * 8 + 5] = next.board[row * 8 + 7].take();
            } else if to % 8 == 2 {
                next.board[row * 8 + 3] = next.board[row * 8].take();
            }
        }

        // Update castling rights
        if pc.kind == ChessKind::King {
            if pc.white {
                next.castling[0] = false;
                next.castling[1] = false;
            } else {
                next.castling[2] = false;
                next.castling[3] = false;
            }
        }
        for sq in [from, to] {
            match sq {
                63 => next.castling[0] = false,
                56 => next.castling[1] = false,
                7 => next.castling[2] = false,
                0 => next.castling[3] = false,
                _ => {}
            }
        }

        // En passant target update
        next.en_passant = None;
        if pc.kind == ChessKind::Pawn && (from / 8).abs_diff(to / 8) == 2 {
            let mid_row = (from / 8 + to / 8) / 2;
            next.en_passant = Some((mid_row * 8 + (from % 8)) as u8);
        }

        if let Some(promo) = mv.promo {
            pc.kind = promo;
        }
        next.board[to] = Some(pc);
        next.board[from] = None;
        next.white_turn = !self.white_turn;
        next
    }

    fn pseudo_moves(&self, white: bool) -> Vec<ChessMove> {
        let mut out = Vec::with_capacity(48);
        for from in 0..64usize {
            let Some(pc) = self.board[from] else {
                continue;
            };
            if pc.white != white {
                continue;
            }
            let r = (from / 8) as i32;
            let c = (from % 8) as i32;
            match pc.kind {
                ChessKind::Pawn => {
                    let dir = if white { -1 } else { 1 };
                    let start_row = if white { 6 } else { 1 };
                    let promo_row = if white { 0 } else { 7 };
                    let nr = r + dir;
                    if (0..8).contains(&nr) {
                        let f1 = (nr * 8 + c) as usize;
                        if self.board[f1].is_none() {
                            let promo = if nr == promo_row {
                                Some(ChessKind::Queen)
                            } else {
                                None
                            };
                            out.push(ChessMove { from: from as u8, to: f1 as u8, promo });
                            if r == start_row {
                                let f2 = ((r + dir * 2) * 8 + c) as usize;
                                if self.board[f2].is_none() {
                                    out.push(ChessMove { from: from as u8, to: f2 as u8, promo: None });
                                }
                            }
                        }
                        for dc in [-1, 1] {
                            let nc = c + dc;
                            if (0..8).contains(&nc) {
                                let cap = (nr * 8 + nc) as usize;
                                let normal_cap = self.board[cap].is_some_and(|t| t.white != white);
                                let ep_cap = self.en_passant == Some(cap as u8);
                                if normal_cap || ep_cap {
                                    let promo = if nr == promo_row {
                                        Some(ChessKind::Queen)
                                    } else {
                                        None
                                    };
                                    out.push(ChessMove { from: from as u8, to: cap as u8, promo });
                                }
                            }
                        }
                    }
                }
                ChessKind::Knight => {
                    for (dr, dc) in [
                        (-2, -1), (-2, 1), (-1, -2), (-1, 2),
                        (1, -2), (1, 2), (2, -1), (2, 1),
                    ] {
                        let nr = r + dr;
                        let nc = c + dc;
                        if (0..8).contains(&nr) && (0..8).contains(&nc) {
                            let to = (nr * 8 + nc) as usize;
                            if self.board[to].is_none_or(|t| t.white != white) {
                                out.push(ChessMove { from: from as u8, to: to as u8, promo: None });
                            }
                        }
                    }
                }
                ChessKind::Bishop | ChessKind::Rook | ChessKind::Queen => {
                    let dirs: &[(i32, i32)] = match pc.kind {
                        ChessKind::Bishop => &[(-1, -1), (-1, 1), (1, -1), (1, 1)],
                        ChessKind::Rook => &[(-1, 0), (1, 0), (0, -1), (0, 1)],
                        _ => &[
                            (-1, -1), (-1, 1), (1, -1), (1, 1),
                            (-1, 0), (1, 0), (0, -1), (0, 1),
                        ],
                    };
                    for &(dr, dc) in dirs {
                        let mut nr = r + dr;
                        let mut nc = c + dc;
                        while (0..8).contains(&nr) && (0..8).contains(&nc) {
                            let to = (nr * 8 + nc) as usize;
                            match self.board[to] {
                                None => out.push(ChessMove { from: from as u8, to: to as u8, promo: None }),
                                Some(t) => {
                                    if t.white != white {
                                        out.push(ChessMove { from: from as u8, to: to as u8, promo: None });
                                    }
                                    break;
                                }
                            }
                            nr += dr;
                            nc += dc;
                        }
                    }
                }
                ChessKind::King => {
                    for dr in -1..=1 {
                        for dc in -1..=1 {
                            if dr == 0 && dc == 0 {
                                continue;
                            }
                            let nr = r + dr;
                            let nc = c + dc;
                            if (0..8).contains(&nr) && (0..8).contains(&nc) {
                                let to = (nr * 8 + nc) as usize;
                                if self.board[to].is_none_or(|t| t.white != white) {
                                    out.push(ChessMove { from: from as u8, to: to as u8, promo: None });
                                }
                            }
                        }
                    }
                    // Castling
                    let (k_idx, q_idx, row_base) = if white { (0, 1, 56usize) } else { (2, 3, 0usize) };
                    if from == row_base + 4 && !self.in_check(white) {
                        if self.castling[k_idx]
                            && self.board[row_base + 5].is_none()
                            && self.board[row_base + 6].is_none()
                            && !self.is_square_attacked(row_base + 5, !white)
                            && !self.is_square_attacked(row_base + 6, !white)
                        {
                            out.push(ChessMove {
                                from: from as u8,
                                to: (row_base + 6) as u8,
                                promo: None,
                            });
                        }
                        if self.castling[q_idx]
                            && self.board[row_base + 1].is_none()
                            && self.board[row_base + 2].is_none()
                            && self.board[row_base + 3].is_none()
                            && !self.is_square_attacked(row_base + 3, !white)
                            && !self.is_square_attacked(row_base + 2, !white)
                        {
                            out.push(ChessMove {
                                from: from as u8,
                                to: (row_base + 2) as u8,
                                promo: None,
                            });
                        }
                    }
                }
            }
        }
        out
    }

    fn legal_moves(&self) -> Vec<ChessMove> {
        let side = self.white_turn;
        let mut legal = Vec::new();
        for mv in self.pseudo_moves(side) {
            let next = self.apply_move(mv);
            if !next.in_check(side) {
                legal.push(mv);
            }
        }
        legal
    }

    fn is_insufficient_material(&self) -> bool {
        let mut minors = 0;
        for pc in self.board.into_iter().flatten() {
            match pc.kind {
                ChessKind::Pawn | ChessKind::Rook | ChessKind::Queen => return false,
                ChessKind::Knight | ChessKind::Bishop => minors += 1,
                ChessKind::King => {}
            }
        }
        minors <= 1
    }

    fn evaluate_for_black(&self) -> i32 {
        let mut score = 0i32;
        for (sq, cell) in self.board.iter().enumerate() {
            let Some(pc) = cell else {
                continue;
            };
            let r = (sq / 8) as i32;
            let c = (sq % 8) as i32;
            let center_dist = ((r - 3).abs() + (c - 3).abs()).min((r - 4).abs() + (c - 4).abs());
            let pos_bonus = match pc.kind {
                ChessKind::Pawn => {
                    let adv = if pc.white { 6 - r } else { r - 1 };
                    adv * 12 + (4 - center_dist).max(0) * 6
                }
                ChessKind::Knight | ChessKind::Bishop => (5 - center_dist).max(0) * 10,
                ChessKind::Queen => (4 - center_dist).max(0) * 4,
                _ => 0,
            };
            let v = pc.value() + pos_bonus;
            if pc.white {
                score -= v;
            } else {
                score += v;
            }
        }
        score
    }
}

fn minimax_black(pos: &Position, depth: u8, mut alpha: i32, mut beta: i32) -> i32 {
    let moves = pos.legal_moves();
    if moves.is_empty() {
        return if pos.in_check(pos.white_turn) {
            if pos.white_turn { 30_000 + depth as i32 } else { -30_000 - depth as i32 }
        } else {
            0
        };
    }
    if depth == 0 || pos.is_insufficient_material() {
        return pos.evaluate_for_black();
    }

    if !pos.white_turn {
        let mut best = i32::MIN + 1;
        for mv in moves {
            let child = pos.apply_move(mv);
            let val = minimax_black(&child, depth - 1, alpha, beta);
            if val > best {
                best = val;
            }
            if best > alpha {
                alpha = best;
            }
            if alpha >= beta {
                break;
            }
        }
        best
    } else {
        let mut best = i32::MAX - 1;
        for mv in moves {
            let child = pos.apply_move(mv);
            let val = minimax_black(&child, depth - 1, alpha, beta);
            if val < best {
                best = val;
            }
            if best < beta {
                beta = best;
            }
            if alpha >= beta {
                break;
            }
        }
        best
    }
}

/// Interactive Chess game (`Player = White`, `Koko = Black`).
#[derive(Debug, Clone)]
pub struct ChessGame {
    pos: Position,
    pub selected: Option<u8>,
    pub legal_targets: Vec<u8>,
    pub last_move: Option<(u8, u8)>,
    pub your_wins: u32,
    pub koko_wins: u32,
    pub draws: u32,
    pub outcome: Option<ChessOutcome>,
    pub in_check: bool,
    pub koko_think_at: Option<Instant>,
}

impl Default for ChessGame {
    fn default() -> Self {
        Self {
            pos: Position::initial(),
            selected: None,
            legal_targets: Vec::new(),
            last_move: None,
            your_wins: 0,
            koko_wins: 0,
            draws: 0,
            outcome: None,
            in_check: false,
            koko_think_at: None,
        }
    }
}

impl ChessGame {
    pub fn piece_at(&self, sq: usize) -> Option<ChessPiece> {
        self.pos.board.get(sq).copied().flatten()
    }

    pub fn is_white_turn(&self) -> bool {
        self.pos.white_turn
    }

    pub fn reset_board(&mut self) {
        self.pos = Position::initial();
        self.selected = None;
        self.legal_targets.clear();
        self.last_move = None;
        self.outcome = None;
        self.in_check = false;
        self.koko_think_at = None;
    }

    /// Handles clicking square `0..64`. Returns `Some(outcome)` if the player's move ends the game.
    pub fn click_square(&mut self, sq: usize) -> Option<ChessOutcome> {
        if self.outcome.is_some() || !self.pos.white_turn || sq >= 64 {
            return None;
        }

        if let Some(from) = self.selected {
            if self.legal_targets.contains(&(sq as u8)) {
                let legal = self.pos.legal_moves();
                if let Some(mv) = legal.into_iter().find(|m| m.from == from && m.to == sq as u8) {
                    self.pos = self.pos.apply_move(mv);
                    self.last_move = Some((mv.from, mv.to));
                    self.selected = None;
                    self.legal_targets.clear();
                    return self.finish_turn(false);
                }
            }
        }

        if let Some(pc) = self.pos.board[sq] {
            if pc.white {
                if self.selected == Some(sq as u8) {
                    self.selected = None;
                    self.legal_targets.clear();
                } else {
                    self.selected = Some(sq as u8);
                    self.legal_targets = self
                        .pos
                        .legal_moves()
                        .into_iter()
                        .filter(|m| m.from == sq as u8)
                        .map(|m| m.to)
                        .collect();
                }
                return None;
            }
        }

        self.selected = None;
        self.legal_targets.clear();
        None
    }

    /// Executes Koko's Black reply once the short thinking delay elapses.
    pub fn step(&mut self, now: Instant) -> Option<ChessOutcome> {
        let ready_at = self.koko_think_at?;
        if now < ready_at || self.outcome.is_some() || self.pos.white_turn {
            return None;
        }
        self.koko_think_at = None;

        let mut moves = self.pos.legal_moves();
        if moves.is_empty() {
            return self.finish_turn(true);
        }

        // Order captures first to sharpen alpha-beta pruning.
        moves.sort_by_key(|m| {
            let cap = self.pos.board[m.to as usize].map_or(0, |p| p.value());
            std::cmp::Reverse(cap + if m.promo.is_some() { 800 } else { 0 })
        });

        let mut best_mv = moves[0];
        let mut best_val = i32::MIN + 1;
        for mv in moves {
            let child = self.pos.apply_move(mv);
            let val = minimax_black(&child, 1, best_val, i32::MAX - 1);
            if val > best_val {
                best_val = val;
                best_mv = mv;
            }
        }

        self.pos = self.pos.apply_move(best_mv);
        self.last_move = Some((best_mv.from, best_mv.to));
        self.finish_turn(true)
    }

    fn finish_turn(&mut self, schedule_none: bool) -> Option<ChessOutcome> {
        self.in_check = self.pos.in_check(self.pos.white_turn);
        let next_moves = self.pos.legal_moves();
        if next_moves.is_empty() {
            let res = if self.in_check {
                if self.pos.white_turn {
                    self.koko_wins += 1;
                    ChessOutcome::BlackWins
                } else {
                    self.your_wins += 1;
                    ChessOutcome::WhiteWins
                }
            } else {
                self.draws += 1;
                ChessOutcome::Draw
            };
            self.outcome = Some(res);
            return Some(res);
        }
        if self.pos.is_insufficient_material() {
            self.draws += 1;
            self.outcome = Some(ChessOutcome::Draw);
            return Some(ChessOutcome::Draw);
        }
        if !schedule_none && !self.pos.white_turn {
            self.koko_think_at = Some(Instant::now() + Duration::from_millis(380));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_20_opening_moves_and_responds() {
        let mut g = ChessGame::default();
        assert_eq!(g.pos.legal_moves().len(), 20);
        // Click e2 (52) -> highlights e3 (44) & e4 (36), play e2-e4
        g.click_square(52);
        assert_eq!(g.legal_targets.len(), 2);
        assert!(g.legal_targets.contains(&36));
        assert_eq!(g.click_square(36), None);
        assert!(!g.is_white_turn());
        assert!(g.koko_think_at.is_some());

        // Trigger AI reply
        let _ = g.step(Instant::now() + Duration::from_secs(1));
        assert!(g.is_white_turn());
        assert!(g.last_move.is_some());
    }
}
