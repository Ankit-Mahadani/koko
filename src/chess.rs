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

const PST_PAWN: [i32; 64] = [
     0,  0,  0,  0,  0,  0,  0,  0,
    50, 50, 50, 50, 50, 50, 50, 50,
    12, 14, 22, 32, 32, 22, 14, 12,
     6,  8, 14, 28, 28, 14,  8,  6,
     2,  2,  6, 22, 22,  6,  2,  2,
     4, -4,-10,  0,  0,-10, -4,  4,
     6, 10, 10,-22,-22, 10, 10,  6,
     0,  0,  0,  0,  0,  0,  0,  0,
];
const PST_KNIGHT: [i32; 64] = [
    -50,-40,-30,-30,-30,-30,-40,-50,
    -40,-20,  0,  4,  4,  0,-20,-40,
    -30,  4, 12, 16, 16, 12,  4,-30,
    -30,  6, 16, 22, 22, 16,  6,-30,
    -30,  2, 16, 22, 22, 16,  2,-30,
    -30,  6, 12, 16, 16, 12,  6,-30,
    -40,-20,  0,  6,  6,  0,-20,-40,
    -50,-40,-30,-30,-30,-30,-40,-50,
];
const PST_BISHOP: [i32; 64] = [
    -20,-10,-10,-10,-10,-10,-10,-20,
    -10,  0,  0,  0,  0,  0,  0,-10,
    -10,  0,  8, 12, 12,  8,  0,-10,
    -10,  6,  6, 12, 12,  6,  6,-10,
    -10,  0, 12, 12, 12, 12,  0,-10,
    -10, 10, 10, 10, 10, 10, 10,-10,
    -10,  8,  0,  0,  0,  0,  8,-10,
    -20,-10,-10,-10,-10,-10,-10,-20,
];
const PST_ROOK: [i32; 64] = [
     0,  0,  2,  6,  6,  2,  0,  0,
     8, 14, 14, 14, 14, 14, 14,  8,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
    -5,  0,  0,  0,  0,  0,  0, -5,
     0,  0,  4,  8,  8,  4,  0,  0,
];
const PST_QUEEN: [i32; 64] = [
    -20,-10,-10, -5, -5,-10,-10,-20,
    -10,  0,  0,  0,  0,  0,  0,-10,
    -10,  0,  6,  6,  6,  6,  0,-10,
     -5,  0,  6,  6,  6,  6,  0, -5,
      0,  0,  6,  6,  6,  6,  0, -5,
    -10,  6,  6,  6,  6,  6,  0,-10,
    -10,  0,  6,  0,  0,  0,  0,-10,
    -20,-10,-10, -5, -5,-10,-10,-20,
];
const PST_KING_MG: [i32; 64] = [
    -30,-40,-40,-50,-50,-40,-40,-30,
    -30,-40,-40,-50,-50,-40,-40,-30,
    -30,-40,-40,-50,-50,-40,-40,-30,
    -30,-40,-40,-50,-50,-40,-40,-30,
    -20,-30,-30,-40,-40,-30,-30,-20,
    -10,-20,-20,-20,-20,-20,-20,-10,
     20, 20,  0,  0,  0,  0, 20, 20,
     20, 32, 12,  0,  0, 12, 32, 20,
];
const PST_KING_EG: [i32; 64] = [
    -50,-40,-30,-20,-20,-30,-40,-50,
    -30,-20,-10,  0,  0,-10,-20,-30,
    -30,-10, 20, 30, 30, 20,-10,-30,
    -30,-10, 30, 40, 40, 30,-10,-30,
    -30,-10, 30, 40, 40, 30,-10,-30,
    -30,-10, 20, 30, 30, 20,-10,-30,
    -30,-30,  0,  0,  0,  0,-30,-30,
    -50,-30,-30,-30,-30,-30,-30,-50,
];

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
        let mut phase = 0i32;
        let mut w_bishops = 0u8;
        let mut b_bishops = 0u8;
        let mut w_pawns_file = [0u8; 8];
        let mut b_pawns_file = [0u8; 8];

        for cell in self.board.iter().flatten() {
            match cell.kind {
                ChessKind::Knight | ChessKind::Bishop => phase += 1,
                ChessKind::Rook => phase += 2,
                ChessKind::Queen => phase += 4,
                _ => {}
            }
        }
        let mg_weight = phase.min(24);
        let eg_weight = 24 - mg_weight;

        for (sq, cell) in self.board.iter().enumerate() {
            let Some(pc) = cell else {
                continue;
            };
            let r = sq / 8;
            let c = sq % 8;
            let idx = if pc.white { sq } else { (7 - r) * 8 + c };
            let pos_bonus = match pc.kind {
                ChessKind::Pawn => {
                    if pc.white {
                        w_pawns_file[c] += 1;
                    } else {
                        b_pawns_file[c] += 1;
                    }
                    PST_PAWN[idx]
                }
                ChessKind::Knight => PST_KNIGHT[idx],
                ChessKind::Bishop => {
                    if pc.white {
                        w_bishops += 1;
                    } else {
                        b_bishops += 1;
                    }
                    PST_BISHOP[idx]
                }
                ChessKind::Rook => PST_ROOK[idx],
                ChessKind::Queen => PST_QUEEN[idx],
                ChessKind::King => (PST_KING_MG[idx] * mg_weight + PST_KING_EG[idx] * eg_weight) / 24,
            };
            let v = pc.value() + pos_bonus;
            if pc.white {
                score -= v;
            } else {
                score += v;
            }
        }

        // Bishop pair + doubled pawn structure + open files for rooks
        if b_bishops >= 2 {
            score += 45;
        }
        if w_bishops >= 2 {
            score -= 45;
        }
        for c in 0..8 {
            if b_pawns_file[c] > 1 {
                score -= 14 * (b_pawns_file[c] as i32 - 1);
            }
            if w_pawns_file[c] > 1 {
                score += 14 * (w_pawns_file[c] as i32 - 1);
            }
        }
        for (sq, cell) in self.board.iter().enumerate() {
            let Some(pc) = cell else {
                continue;
            };
            let c = sq % 8;
            if pc.kind == ChessKind::Rook {
                let own = if pc.white { w_pawns_file[c] } else { b_pawns_file[c] };
                let opp = if pc.white { b_pawns_file[c] } else { w_pawns_file[c] };
                let bonus = if own == 0 && opp == 0 {
                    20
                } else if own == 0 {
                    10
                } else {
                    0
                };
                if pc.white {
                    score -= bonus;
                } else {
                    score += bonus;
                }
            } else if pc.kind == ChessKind::Pawn {
                let r = sq / 8;
                let mut passed = true;
                let adj_start = c.saturating_sub(1);
                let adj_end = (c + 1).min(7);
                if pc.white {
                    'w_chk: for rr in 0..r {
                        for cc in adj_start..=adj_end {
                            if matches!(self.board[rr * 8 + cc], Some(p) if !p.white && p.kind == ChessKind::Pawn) {
                                passed = false;
                                break 'w_chk;
                            }
                        }
                    }
                    if passed {
                        score -= 15 + (6 - r as i32) * 10;
                    }
                } else {
                    'b_chk: for rr in (r + 1)..8 {
                        for cc in adj_start..=adj_end {
                            if matches!(self.board[rr * 8 + cc], Some(p) if p.white && p.kind == ChessKind::Pawn) {
                                passed = false;
                                break 'b_chk;
                            }
                        }
                    }
                    if passed {
                        score += 15 + (r as i32 - 1) * 10;
                    }
                }
            }
        }
        score
    }
}

fn move_order_score(pos: &Position, mv: ChessMove) -> i32 {
    let mut s = 0i32;
    if let Some(victim) = pos.board[mv.to as usize] {
        let attacker = pos.board[mv.from as usize].map_or(100, |p| p.value());
        s += 10_000 + victim.value() * 10 - attacker;
    } else if pos.board[mv.from as usize].is_some_and(|p| p.kind == ChessKind::Pawn)
        && Some(mv.to) == pos.en_passant
    {
        s += 10_900;
    }
    if let Some(promo) = mv.promo {
        s += match promo {
            ChessKind::Queen => 9_000,
            _ => 3_000,
        };
    }
    if pos.board[mv.from as usize].is_some_and(|p| p.kind == ChessKind::King)
        && (mv.from as usize).abs_diff(mv.to as usize) == 2
    {
        s += 250;
    }
    let to_r = (mv.to / 8) as i32;
    let to_c = (mv.to % 8) as i32;
    s += (4 - ((to_r - 3).abs().min((to_r - 4).abs()) + (to_c - 3).abs().min((to_c - 4).abs()))) * 6;
    s
}

fn order_moves(pos: &Position, moves: &mut [ChessMove]) {
    moves.sort_by_cached_key(|&mv| std::cmp::Reverse(move_order_score(pos, mv)));
}

fn quiesce_black(
    pos: &Position,
    mut alpha: i32,
    mut beta: i32,
    q_depth: u8,
    nodes: &mut u32,
    deadline: Option<Instant>,
) -> Option<i32> {
    *nodes = nodes.wrapping_add(1);
    if (*nodes & 1023) == 0 && deadline.is_some_and(|d| Instant::now() >= d) {
        return None;
    }
    let stand = pos.evaluate_for_black();
    if q_depth == 0 {
        return Some(stand);
    }

    let maximizing = !pos.white_turn;
    if maximizing {
        if stand >= beta {
            return Some(beta);
        }
        if stand > alpha {
            alpha = stand;
        }
        let mut caps: Vec<ChessMove> = pos
            .legal_moves()
            .into_iter()
            .filter(|m| {
                pos.board[m.to as usize].is_some()
                    || m.promo.is_some()
                    || (pos.board[m.from as usize].is_some_and(|p| p.kind == ChessKind::Pawn)
                        && Some(m.to) == pos.en_passant)
            })
            .collect();
        order_moves(pos, &mut caps);
        for mv in caps {
            let child = pos.apply_move(mv);
            let score = quiesce_black(&child, alpha, beta, q_depth - 1, nodes, deadline)?;
            if score >= beta {
                return Some(beta);
            }
            if score > alpha {
                alpha = score;
            }
        }
        Some(alpha)
    } else {
        if stand <= alpha {
            return Some(alpha);
        }
        if stand < beta {
            beta = stand;
        }
        let mut caps: Vec<ChessMove> = pos
            .legal_moves()
            .into_iter()
            .filter(|m| {
                pos.board[m.to as usize].is_some()
                    || m.promo.is_some()
                    || (pos.board[m.from as usize].is_some_and(|p| p.kind == ChessKind::Pawn)
                        && Some(m.to) == pos.en_passant)
            })
            .collect();
        order_moves(pos, &mut caps);
        for mv in caps {
            let child = pos.apply_move(mv);
            let score = quiesce_black(&child, alpha, beta, q_depth - 1, nodes, deadline)?;
            if score <= alpha {
                return Some(alpha);
            }
            if score < beta {
                beta = score;
            }
        }
        Some(beta)
    }
}

fn search_black(
    pos: &Position,
    depth: u8,
    ext_left: u8,
    mut alpha: i32,
    mut beta: i32,
    use_quiesce: bool,
    nodes: &mut u32,
    deadline: Option<Instant>,
) -> Option<i32> {
    *nodes = nodes.wrapping_add(1);
    if (*nodes & 1023) == 0 && deadline.is_some_and(|d| Instant::now() >= d) {
        return None;
    }

    let mut moves = pos.legal_moves();
    let in_check = pos.in_check(pos.white_turn);
    if moves.is_empty() {
        return Some(if in_check {
            if pos.white_turn { 30_000 + depth as i32 } else { -30_000 - depth as i32 }
        } else {
            0
        });
    }
    if pos.is_insufficient_material() {
        return Some(0);
    }

    let next_depth = if depth == 0 && in_check && ext_left > 0 {
        1
    } else {
        depth
    };
    if next_depth == 0 {
        return if use_quiesce {
            quiesce_black(pos, alpha, beta, 5, nodes, deadline)
        } else {
            Some(pos.evaluate_for_black())
        };
    }

    order_moves(pos, &mut moves);
    let next_ext = if in_check && depth == 0 {
        ext_left.saturating_sub(1)
    } else {
        ext_left
    };

    if !pos.white_turn {
        let mut best = i32::MIN + 1;
        for mv in moves {
            let child = pos.apply_move(mv);
            let val = search_black(&child, next_depth - 1, next_ext, alpha, beta, use_quiesce, nodes, deadline)?;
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
        Some(best)
    } else {
        let mut best = i32::MAX - 1;
        for mv in moves {
            let child = pos.apply_move(mv);
            let val = search_black(&child, next_depth - 1, next_ext, alpha, beta, use_quiesce, nodes, deadline)?;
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
        Some(best)
    }
}

fn opening_book_reply(pos: &Position, ply: u16, legal: &[ChessMove]) -> Option<ChessMove> {
    if ply > 4 || pos.white_turn {
        return None;
    }
    let has = |from: u8, to: u8| legal.iter().copied().find(|m| m.from == from && m.to == to);
    let is_piece = |sq: usize, white: bool, kind: ChessKind| {
        matches!(pos.board[sq], Some(p) if p.white == white && p.kind == kind)
    };
    if ply == 1 {
        // 1. e4 -> c5 (Sicilian Defense), 1. d4 -> Nf6, 1. c4 -> e5
        if is_piece(36, true, ChessKind::Pawn) && pos.board[52].is_none() {
            return has(10, 26); // c7-c5
        }
        if is_piece(35, true, ChessKind::Pawn) && pos.board[51].is_none() {
            return has(6, 21); // Ng8-f6
        }
        if is_piece(34, true, ChessKind::Pawn) && pos.board[50].is_none() {
            return has(12, 28); // e7-e5
        }
        return has(11, 27); // d7-d5 solid fallback
    }
    if ply == 3 {
        // After 1.e4 c5 2.Nf3 -> d6 or Nc6
        if is_piece(26, false, ChessKind::Pawn) && is_piece(45, true, ChessKind::Knight) {
            return has(11, 19).or_else(|| has(1, 18));
        }
        // After 1.d4 Nf6 2.c4 -> e6
        if is_piece(21, false, ChessKind::Knight) && is_piece(34, true, ChessKind::Pawn) {
            return has(12, 20);
        }
    }
    None
}

/// Interactive Chess game (`Player = White`, `Koko = Black`).
#[derive(Debug, Clone)]
pub struct ChessGame {
    pos: Position,
    pub started: bool,
    pub elo: u16,
    ply_count: u16,
    prng: u32,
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
            started: false,
            elo: 1200,
            ply_count: 0,
            prng: 0xC4E5_3000,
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

    pub fn set_elo(&mut self, elo: u16) {
        if !self.started {
            let snapped = ((elo.clamp(200, 3000) + 50) / 100) * 100;
            self.elo = snapped.clamp(200, 3000);
        }
    }

    pub fn adjust_elo(&mut self, delta: i16) {
        let next = (self.elo as i32 + delta as i32).clamp(200, 3000) as u16;
        self.set_elo(next);
    }

    pub fn elo_tier_label(&self) -> &'static str {
        match self.elo {
            ..=500 => "Easy",
            600..=1100 => "Club",
            1200..=1700 => "Sharp",
            1800..=2300 => "Master",
            2400..=2800 => "Grandmaster",
            _ => "3000 Unbeatable",
        }
    }

    pub fn start_match(&mut self) {
        self.pos = Position::initial();
        self.started = true;
        self.ply_count = 0;
        self.selected = None;
        self.legal_targets.clear();
        self.last_move = None;
        self.outcome = None;
        self.in_check = false;
        self.koko_think_at = None;
    }

    pub fn reset_board(&mut self) {
        self.pos = Position::initial();
        self.started = false;
        self.ply_count = 0;
        self.selected = None;
        self.legal_targets.clear();
        self.last_move = None;
        self.outcome = None;
        self.in_check = false;
        self.koko_think_at = None;
    }

    fn next_rand(&mut self) -> u32 {
        let mut x = self.prng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.prng = x;
        x
    }

    /// Handles clicking square `0..64`. Returns `Some(outcome)` if the player's move ends the game.
    pub fn click_square(&mut self, sq: usize) -> Option<ChessOutcome> {
        if !self.started || self.outcome.is_some() || !self.pos.white_turn || sq >= 64 {
            return None;
        }

        if let Some(from) = self.selected {
            if self.legal_targets.contains(&(sq as u8)) {
                let legal = self.pos.legal_moves();
                if let Some(mv) = legal.into_iter().find(|m| m.from == from && m.to == sq as u8) {
                    self.pos = self.pos.apply_move(mv);
                    self.ply_count = self.ply_count.saturating_add(1);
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

    /// Executes Koko's Black reply scaled cleanly from `200` (Easy) to `3000` (Hardest).
    pub fn step(&mut self, now: Instant) -> Option<ChessOutcome> {
        let ready_at = self.koko_think_at?;
        if !self.started || now < ready_at || self.outcome.is_some() || self.pos.white_turn {
            return None;
        }
        self.koko_think_at = None;

        let mut moves = self.pos.legal_moves();
        if moves.is_empty() {
            return self.finish_turn(true);
        }

        let chosen = self.pick_black_move(&mut moves);
        self.pos = self.pos.apply_move(chosen);
        self.ply_count = self.ply_count.saturating_add(1);
        self.last_move = Some((chosen.from, chosen.to));
        self.finish_turn(true)
    }

    fn pick_black_move(&mut self, moves: &mut [ChessMove]) -> ChessMove {
        if self.elo >= 1800 {
            if let Some(book_mv) = opening_book_reply(&self.pos, self.ply_count, moves) {
                return book_mv;
            }
        }

        order_moves(&self.pos, moves);

        let pieces_left = self.pos.board.iter().flatten().count();
        let (max_depth, use_quiesce, ext, slack_cp, max_pool) = match self.elo {
            ..=400 => {
                let cp = 130 - ((self.elo.saturating_sub(200) as i32) * 30 / 100);
                (0u8, false, 0u8, cp.max(60), 4usize)
            }
            500..=1100 => {
                let cp = 50 - (((self.elo - 500) as i32) * 6 / 100);
                (1, false, 0, cp.max(12), 2)
            }
            1200..=1700 => (if self.elo >= 1500 { 2 } else { 1 }, true, 1, 0, 1),
            1800..=2400 => (if self.elo >= 2200 { 3 } else { 2 }, true, 1, 0, 1),
            _ => {
                let target = if pieces_left <= 10 { 5 } else { 4 };
                (target, true, 2, 0, 1)
            }
        };

        let mut scored: Vec<(ChessMove, i32)> = Vec::with_capacity(moves.len());
        let mut nodes = 0u32;

        // First baseline pass (guaranteed completion: 1-ply for low ELO, depth 2..3 otherwise).
        let base_depth = max_depth.min(2);
        for &mv in moves.iter() {
            let child = self.pos.apply_move(mv);
            let val = search_black(
                &child,
                base_depth,
                ext,
                i32::MIN + 1,
                i32::MAX - 1,
                use_quiesce,
                &mut nodes,
                None,
            )
            .unwrap_or(0);
            scored.push((mv, val));
        }

        if max_depth > base_depth {
            let deadline = Some(Instant::now() + Duration::from_millis(if self.elo >= 2900 { 180 } else { 90 }));
            'id_loop: for d in (base_depth + 1)..=max_depth {
                // Re-order root moves by previous iteration score for optimal alpha-beta cutoffs.
                scored.sort_by_key(|&(_, s)| std::cmp::Reverse(s));
                let mut iter_scores: Vec<(ChessMove, i32)> = Vec::with_capacity(scored.len());
                let mut alpha = i32::MIN + 1;
                for &(mv, _) in &scored {
                    let child = self.pos.apply_move(mv);
                    let Some(val) = search_black(
                        &child,
                        d,
                        ext,
                        alpha,
                        i32::MAX - 1,
                        use_quiesce,
                        &mut nodes,
                        deadline,
                    ) else {
                        break 'id_loop;
                    };
                    if val > alpha {
                        alpha = val;
                    }
                    iter_scores.push((mv, val));
                }
                scored = iter_scores;
            }
        }

        scored.sort_by_key(|&(_, s)| std::cmp::Reverse(s));
        let best_score = scored[0].1;
        if slack_cp > 0 && scored.len() > 1 {
            let eligible: Vec<ChessMove> = scored
                .iter()
                .take(max_pool)
                .filter(|&&(_, s)| best_score - s <= slack_cp)
                .map(|&(m, _)| m)
                .collect();
            if eligible.len() > 1 {
                let idx = (self.next_rand() as usize) % eligible.len();
                return eligible[idx];
            }
        }
        scored[0].0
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
        assert!(!g.started);
        assert_eq!(g.pos.legal_moves().len(), 20);
        // Must pick ELO / start match before moving
        assert_eq!(g.click_square(52), None);
        assert_eq!(g.selected, None);

        g.set_elo(200);
        assert_eq!(g.elo, 200);
        assert_eq!(g.elo_tier_label(), "Easy");
        g.set_elo(3000);
        assert_eq!(g.elo, 3000);
        assert_eq!(g.elo_tier_label(), "3000 Unbeatable");

        g.start_match();
        assert!(g.started);
        // Click e2 (52) -> highlights e3 (44) & e4 (36), play e2-e4
        g.click_square(52);
        assert_eq!(g.legal_targets.len(), 2);
        assert!(g.legal_targets.contains(&36));
        assert_eq!(g.click_square(36), None);
        assert!(!g.is_white_turn());
        assert!(g.koko_think_at.is_some());

        // Trigger 3000 ELO reply (Sicilian Defense 1...c5 from GM book)
        let _ = g.step(Instant::now() + Duration::from_secs(1));
        assert!(g.is_white_turn());
        assert_eq!(g.last_move, Some((10, 26)));

        // Reset returns cleanly to pre-game ELO selector
        g.reset_board();
        assert!(!g.started);
    }
}
