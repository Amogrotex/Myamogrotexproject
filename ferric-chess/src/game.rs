use chrono::Utc;
use serde::{Deserialize, Serialize};
use shakmaty::{
    fen::Fen, san::SanPlus, uci::UciMove, CastlingMode, Chess, Color, EnPassantMode, Outcome,
    Position,
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum GameError {
    #[error("This game has ended. Start a new game to keep playing.")]
    GameOver,
    #[error("That is not a valid chess move.")]
    InvalidMove,
    #[error("That move is not legal in the current position.")]
    IllegalMove,
    #[error("There is no move to take back yet.")]
    NothingToUndo,
    #[error("You can only move on your turn.")]
    WrongTurn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Actor {
    Human,
    Engine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Spark,
    Casual,
    Club,
    Expert,
    Master,
}

impl Level {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "spark" => Some(Self::Spark),
            "casual" => Some(Self::Casual),
            "club" => Some(Self::Club),
            "expert" => Some(Self::Expert),
            "master" => Some(Self::Master),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Spark => "spark",
            Self::Casual => "casual",
            Self::Club => "club",
            Self::Expert => "expert",
            Self::Master => "master",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Spark => "Spark",
            Self::Casual => "Casual",
            Self::Club => "Club",
            Self::Expert => "Expert",
            Self::Master => "Master",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Spark => "A gentle introduction",
            Self::Casual => "Relaxed, forgiving play",
            Self::Club => "A balanced challenge",
            Self::Expert => "Sharp and unforgiving",
            Self::Master => "Maximum engine strength",
        }
    }

    pub fn skill(self) -> u8 {
        match self {
            Self::Spark => 0,
            Self::Casual => 4,
            Self::Club => 8,
            Self::Expert => 14,
            Self::Master => 20,
        }
    }

    pub fn movetime_ms(self) -> u64 {
        match self {
            Self::Spark => 120,
            Self::Casual => 220,
            Self::Club => 420,
            Self::Expert => 750,
            Self::Master => 1_200,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub uci: String,
    pub san: String,
    pub fen: String,
    pub actor: Actor,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Evaluation {
    /// Centipawns from White's perspective.
    pub cp: i32,
    /// Mate distance from White's perspective, when available.
    pub mate: Option<i32>,
    pub depth: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct LegalMove {
    pub uci: String,
    pub from: String,
    pub to: String,
    pub promotion: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GameView {
    pub fen: String,
    pub initial_fen: String,
    pub turn: String,
    pub human_color: String,
    pub engine_color: String,
    pub legal_moves: Vec<LegalMove>,
    pub history: Vec<HistoryEntry>,
    pub last_move: Option<LegalMove>,
    pub in_check: bool,
    pub check_square: Option<String>,
    pub phase: String,
    pub result: String,
    pub reason: Option<String>,
    pub winner: Option<String>,
    pub can_undo: bool,
    pub level: String,
    pub level_name: String,
    pub level_description: String,
    pub evaluation: Evaluation,
    pub engine_name: String,
}

#[derive(Debug, Clone)]
pub struct Game {
    positions: Vec<Chess>,
    evaluations: Vec<Evaluation>,
    pub history: Vec<HistoryEntry>,
    pub human_color: Color,
    pub level: Level,
    pub resigned_by: Option<Color>,
}

impl Game {
    pub fn new(human_color: Color, level: Level) -> Self {
        Self {
            positions: vec![Chess::default()],
            evaluations: vec![Evaluation::default()],
            history: Vec::new(),
            human_color,
            level,
            resigned_by: None,
        }
    }

    pub fn current(&self) -> &Chess {
        self.positions
            .last()
            .expect("a game always has at least one position")
    }

    pub fn engine_color(&self) -> Color {
        !self.human_color
    }

    pub fn evaluation(&self) -> Evaluation {
        *self
            .evaluations
            .last()
            .expect("a game always has an evaluation")
    }

    pub fn is_active(&self) -> bool {
        self.resigned_by.is_none() && self.current().outcome().is_none()
    }

    pub fn fen(&self) -> String {
        Fen::from_position(self.current().clone(), EnPassantMode::Legal).to_string()
    }

    pub fn legal_moves(&self) -> Vec<LegalMove> {
        if !self.is_active() {
            return Vec::new();
        }

        self.current()
            .legal_moves()
            .iter()
            .filter_map(|mv| {
                let uci = UciMove::from_move(mv, CastlingMode::Standard).to_string();
                Some(LegalMove {
                    from: uci.get(0..2)?.to_owned(),
                    to: uci.get(2..4)?.to_owned(),
                    promotion: uci.get(4..5).map(str::to_owned),
                    uci,
                })
            })
            .collect()
    }

    pub fn apply_uci(&mut self, uci: &str, actor: Actor) -> Result<HistoryEntry, GameError> {
        if !self.is_active() {
            return Err(GameError::GameOver);
        }

        let position = self.current().clone();
        let parsed = UciMove::from_ascii(uci.as_bytes()).map_err(|_| GameError::InvalidMove)?;
        let mv = parsed
            .to_move(&position)
            .map_err(|_| GameError::IllegalMove)?;
        let san = SanPlus::from_move(position.clone(), &mv).to_string();

        let mut next = position;
        next.play_unchecked(&mv);
        let fen = Fen::from_position(next.clone(), EnPassantMode::Legal).to_string();
        let entry = HistoryEntry {
            uci: uci.to_owned(),
            san,
            fen,
            actor,
        };

        self.history.push(entry.clone());
        self.positions.push(next);
        let evaluation = self.evaluation();
        self.evaluations.push(evaluation);
        Ok(entry)
    }

    pub fn apply_human_uci(&mut self, uci: &str) -> Result<HistoryEntry, GameError> {
        if self.current().turn() != self.human_color {
            return Err(GameError::WrongTurn);
        }
        self.apply_uci(uci, Actor::Human)
    }

    pub fn apply_engine_uci(&mut self, uci: &str) -> Result<HistoryEntry, GameError> {
        if self.current().turn() != self.engine_color() {
            return Err(GameError::WrongTurn);
        }
        self.apply_uci(uci, Actor::Engine)
    }

    pub fn set_evaluation(&mut self, mut cp: i32, mut mate: Option<i32>, depth: u8) {
        // Stockfish reports scores from the side-to-move's perspective.
        // Engine searches only run on the engine's turn, so normalize to White.
        if self.engine_color() == Color::Black {
            cp = -cp;
            mate = mate.map(|value| -value);
        }
        let evaluation = Evaluation { cp, mate, depth };
        if let Some(last) = self.evaluations.last_mut() {
            *last = evaluation;
        }
    }

    /// Restores an already normalized client snapshot evaluation.
    pub fn restore_evaluation(&mut self, evaluation: Evaluation) {
        if let Some(last) = self.evaluations.last_mut() {
            *last = evaluation;
        }
    }

    /// Takes back the last human decision and everything played after it.
    pub fn undo(&mut self) -> Result<(), GameError> {
        let last_human = self
            .history
            .iter()
            .rposition(|entry| entry.actor == Actor::Human)
            .ok_or(GameError::NothingToUndo)?;

        self.history.truncate(last_human);
        self.positions.truncate(last_human + 1);
        self.evaluations.truncate(last_human + 1);
        self.resigned_by = None;
        Ok(())
    }

    pub fn resign(&mut self) {
        self.resigned_by = Some(self.human_color);
    }

    pub fn result(&self) -> String {
        if let Some(loser) = self.resigned_by {
            return match !loser {
                Color::White => "1-0",
                Color::Black => "0-1",
            }
            .to_owned();
        }
        match self.current().outcome() {
            Some(Outcome::Decisive {
                winner: Color::White,
            }) => "1-0".to_owned(),
            Some(Outcome::Decisive {
                winner: Color::Black,
            }) => "0-1".to_owned(),
            Some(Outcome::Draw) => "1/2-1/2".to_owned(),
            None => "*".to_owned(),
        }
    }

    pub fn reason(&self) -> Option<String> {
        if self.resigned_by.is_some() {
            return Some("resignation".to_owned());
        }
        let position = self.current();
        if position.is_checkmate() {
            Some("checkmate".to_owned())
        } else if position.is_stalemate() {
            Some("stalemate".to_owned())
        } else if position.is_insufficient_material() {
            Some("insufficient material".to_owned())
        } else if position.outcome().is_some() {
            Some("draw".to_owned())
        } else {
            None
        }
    }

    pub fn winner(&self) -> Option<Color> {
        if let Some(loser) = self.resigned_by {
            return Some(!loser);
        }
        match self.current().outcome() {
            Some(Outcome::Decisive { winner }) => Some(winner),
            _ => None,
        }
    }

    pub fn view(&self, engine_name: &str) -> GameView {
        let position = self.current();
        let in_check = position.is_check();
        let turn = position.turn();
        let fen = self.fen();
        let phase = if self.is_active() { "active" } else { "over" };
        let initial_fen = Fen::from_position(
            self.positions.first().expect("initial position").clone(),
            EnPassantMode::Legal,
        )
        .to_string();

        GameView {
            check_square: in_check.then(|| king_square(&fen, turn)),
            fen,
            initial_fen,
            turn: color_name(turn).to_owned(),
            human_color: color_name(self.human_color).to_owned(),
            engine_color: color_name(self.engine_color()).to_owned(),
            legal_moves: self.legal_moves(),
            history: self.history.clone(),
            last_move: self
                .history
                .last()
                .and_then(|entry| move_to_legal(&entry.uci)),
            in_check,
            phase: phase.to_owned(),
            result: self.result(),
            reason: self.reason(),
            winner: self.winner().map(|color| color_name(color).to_owned()),
            can_undo: self.history.iter().any(|entry| entry.actor == Actor::Human),
            level: self.level.id().to_owned(),
            level_name: self.level.name().to_owned(),
            level_description: self.level.description().to_owned(),
            evaluation: self.evaluation(),
            engine_name: engine_name.to_owned(),
        }
    }

    pub fn pgn(&self, engine_name: &str) -> String {
        let white = if self.human_color == Color::White {
            "You"
        } else {
            engine_name
        };
        let black = if self.human_color == Color::Black {
            "You"
        } else {
            engine_name
        };
        let result = self.result();
        let mut pgn = format!(
            "[Event \"Ferric Casual Game\"]\n[Site \"Ferric Chess\"]\n[Date \"{}\"]\n[White \"{}\"]\n[Black \"{}\"]\n[Result \"{}\"]\n\n",
            Utc::now().format("%Y.%m.%d"),
            white,
            black,
            result
        );

        let mut notation = String::new();
        for (index, entry) in self.history.iter().enumerate() {
            if index % 2 == 0 {
                notation.push_str(&format!("{}. ", index / 2 + 1));
            }
            notation.push_str(&entry.san);
            notation.push(' ');
        }
        notation.push_str(&result);
        pgn.push_str(&wrap_pgn(&notation));
        pgn.push('\n');
        pgn
    }
}

pub fn color_name(color: Color) -> &'static str {
    match color {
        Color::White => "white",
        Color::Black => "black",
    }
}

fn move_to_legal(uci: &str) -> Option<LegalMove> {
    Some(LegalMove {
        from: uci.get(0..2)?.to_owned(),
        to: uci.get(2..4)?.to_owned(),
        promotion: uci.get(4..5).map(str::to_owned),
        uci: uci.to_owned(),
    })
}

fn king_square(fen: &str, color: Color) -> String {
    let target = if color == Color::White { 'K' } else { 'k' };
    let placement = fen.split_whitespace().next().unwrap_or_default();
    for (row, rank) in placement.split('/').enumerate() {
        let mut file = 0usize;
        for symbol in rank.chars() {
            if let Some(empty) = symbol.to_digit(10) {
                file += empty as usize;
            } else {
                if symbol == target {
                    let file_char = char::from(b'a' + file as u8);
                    let rank_char = char::from(b'8' - row as u8);
                    return format!("{file_char}{rank_char}");
                }
                file += 1;
            }
        }
    }
    String::new()
}

fn wrap_pgn(text: &str) -> String {
    let mut output = String::new();
    let mut line_len = 0usize;
    for word in text.split_whitespace() {
        let needed = word.len() + usize::from(line_len > 0);
        if line_len > 0 && line_len + needed > 80 {
            output.push('\n');
            line_len = 0;
        } else if line_len > 0 {
            output.push(' ');
            line_len += 1;
        }
        output.push_str(word);
        line_len += word.len();
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_position_has_twenty_legal_moves() {
        let game = Game::new(Color::White, Level::Casual);
        assert_eq!(game.legal_moves().len(), 20);
        assert!(game.legal_moves().iter().any(|mv| mv.uci == "e2e4"));
    }

    #[test]
    fn applies_san_and_detects_fools_mate() {
        let mut game = Game::new(Color::White, Level::Casual);
        game.apply_uci("f2f3", Actor::Human).unwrap();
        game.apply_uci("e7e5", Actor::Engine).unwrap();
        game.apply_uci("g2g4", Actor::Human).unwrap();
        let mate = game.apply_uci("d8h4", Actor::Engine).unwrap();
        assert_eq!(mate.san, "Qh4#");
        assert!(!game.is_active());
        assert_eq!(game.result(), "0-1");
        assert_eq!(game.reason().as_deref(), Some("checkmate"));
        assert_eq!(game.winner(), Some(Color::Black));
        assert_eq!(game.view("Stockfish").check_square.as_deref(), Some("e1"));
    }

    #[test]
    fn rejects_illegal_moves_without_mutating_game() {
        let mut game = Game::new(Color::White, Level::Casual);
        assert!(game.apply_human_uci("e2e5").is_err());
        assert!(game.history.is_empty());
        assert_eq!(game.fen(), Game::new(Color::White, Level::Casual).fen());
    }

    #[test]
    fn undo_returns_to_last_human_decision() {
        let mut game = Game::new(Color::White, Level::Casual);
        game.apply_uci("e2e4", Actor::Human).unwrap();
        game.apply_uci("e7e5", Actor::Engine).unwrap();
        game.apply_uci("g1f3", Actor::Human).unwrap();
        game.apply_uci("b8c6", Actor::Engine).unwrap();
        game.undo().unwrap();
        assert_eq!(game.history.len(), 2);
        assert_eq!(game.current().turn(), Color::White);
        assert_eq!(game.history.last().unwrap().san, "e5");
    }

    #[test]
    fn supports_standard_castling() {
        let mut game = Game::new(Color::White, Level::Casual);
        for (uci, actor) in [
            ("e2e4", Actor::Human),
            ("e7e5", Actor::Engine),
            ("g1f3", Actor::Human),
            ("b8c6", Actor::Engine),
            ("f1c4", Actor::Human),
            ("g8f6", Actor::Engine),
        ] {
            game.apply_uci(uci, actor).unwrap();
        }
        assert!(game.legal_moves().iter().any(|mv| mv.uci == "e1g1"));
        let castle = game.apply_uci("e1g1", Actor::Human).unwrap();
        assert_eq!(castle.san, "O-O");
        let placement = castle.fen.split_whitespace().next().unwrap();
        assert!(placement.ends_with("PPPP1PPP/RNBQ1RK1"));
    }

    #[test]
    fn supports_en_passant_capture() {
        let mut game = Game::new(Color::White, Level::Casual);
        for (uci, actor) in [
            ("e2e4", Actor::Human),
            ("a7a6", Actor::Engine),
            ("e4e5", Actor::Human),
            ("d7d5", Actor::Engine),
        ] {
            game.apply_uci(uci, actor).unwrap();
        }
        assert!(game.legal_moves().iter().any(|mv| mv.uci == "e5d6"));
        let capture = game.apply_uci("e5d6", Actor::Human).unwrap();
        assert_eq!(capture.san, "exd6");
        assert!(capture
            .fen
            .starts_with("rnbqkbnr/1pp1pppp/p2P4/8/8/8/PPPP1PPP/RNBQKBNR"));
    }

    #[test]
    fn supports_underpromotion_and_queen_promotion() {
        let mut game = Game::new(Color::White, Level::Casual);
        for (uci, actor) in [
            ("a2a4", Actor::Human),
            ("h7h5", Actor::Engine),
            ("a4a5", Actor::Human),
            ("h5h4", Actor::Engine),
            ("a5a6", Actor::Human),
            ("h4h3", Actor::Engine),
            ("a6b7", Actor::Human),
            ("h3g2", Actor::Engine),
        ] {
            game.apply_uci(uci, actor).unwrap();
        }
        for role in ["q", "r", "b", "n"] {
            assert!(game
                .legal_moves()
                .iter()
                .any(|mv| mv.uci == format!("b7a8{role}")));
        }
        let promotion = game.apply_uci("b7a8q", Actor::Human).unwrap();
        assert_eq!(promotion.san, "bxa8=Q");
        assert!(promotion
            .fen
            .starts_with("Qnbqkbnr/p1ppppp1/8/8/8/8/1PPPPPpP/RNBQKBNR"));
    }

    #[test]
    fn produces_standard_pgn() {
        let mut game = Game::new(Color::White, Level::Casual);
        game.apply_uci("e2e4", Actor::Human).unwrap();
        game.apply_uci("e7e5", Actor::Engine).unwrap();
        game.apply_uci("g1f3", Actor::Human).unwrap();
        let pgn = game.pgn("Stockfish 17");
        assert!(pgn.contains("[White \"You\"]"));
        assert!(pgn.contains("[Black \"Stockfish 17\"]"));
        assert!(pgn.contains("1. e4 e5 2. Nf3 *"));
    }
}
