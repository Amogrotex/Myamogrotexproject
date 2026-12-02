use std::{process::Stdio, time::Duration};

use thiserror::Error;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

use crate::game::Level;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("Could not start Stockfish. Install it or set STOCKFISH_BIN to its path.")]
    Start(#[source] std::io::Error),
    #[error("Lost the connection to Stockfish: {0}")]
    Io(#[from] std::io::Error),
    #[error("Stockfish took too long to respond.")]
    Timeout,
    #[error("Stockfish returned an unexpected response: {0}")]
    Protocol(String),
}

#[derive(Debug, Clone)]
pub struct EngineMove {
    pub uci: String,
    pub cp: i32,
    pub mate: Option<i32>,
    pub depth: u8,
}

pub struct Stockfish {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    pub name: String,
}

impl Stockfish {
    pub async fn spawn() -> Result<Self, EngineError> {
        let binary = std::env::var("STOCKFISH_BIN").unwrap_or_else(|_| "stockfish".to_owned());
        Self::spawn_with_path(&binary).await
    }

    pub async fn spawn_with_path(binary: &str) -> Result<Self, EngineError> {
        let mut child = Command::new(binary)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(EngineError::Start)?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| EngineError::Protocol("Stockfish stdin was not available".to_owned()))?;
        let stdout = child.stdout.take().ok_or_else(|| {
            EngineError::Protocol("Stockfish stdout was not available".to_owned())
        })?;

        let mut engine = Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            name: "Stockfish".to_owned(),
        };
        engine.initialize().await?;
        Ok(engine)
    }

    async fn initialize(&mut self) -> Result<(), EngineError> {
        self.send("uci").await?;
        timeout(Duration::from_secs(10), async {
            loop {
                let line = self.read_line().await?;
                if let Some(name) = line.strip_prefix("id name ") {
                    self.name = name.trim().to_owned();
                }
                if line.trim() == "uciok" {
                    break;
                }
            }
            Ok::<(), EngineError>(())
        })
        .await
        .map_err(|_| EngineError::Timeout)??;

        self.send("setoption name Threads value 1").await?;
        self.send("setoption name Hash value 32").await?;
        self.ready().await?;
        Ok(())
    }

    pub async fn new_game(&mut self) -> Result<(), EngineError> {
        self.send("ucinewgame").await?;
        self.ready().await
    }

    pub async fn best_move(&mut self, fen: &str, level: Level) -> Result<EngineMove, EngineError> {
        self.search(fen, level.skill(), level.movetime_ms()).await
    }

    /// Runs a full-strength, time-bounded search for hints and fast analysis.
    pub async fn analyze(&mut self, fen: &str) -> Result<EngineMove, EngineError> {
        self.search(fen, 20, 400).await
    }

    pub async fn hint(&mut self, fen: &str) -> Result<EngineMove, EngineError> {
        self.analyze(fen).await
    }

    async fn search(
        &mut self,
        fen: &str,
        skill: u8,
        movetime_ms: u64,
    ) -> Result<EngineMove, EngineError> {
        self.send(&format!("setoption name Skill Level value {skill}"))
            .await?;
        self.ready().await?;
        self.send(&format!("position fen {fen}")).await?;
        self.send(&format!("go movetime {movetime_ms}")).await?;

        let wait = Duration::from_millis(movetime_ms + 8_000);
        timeout(wait, async {
            let mut best: Option<EngineMove> = None;
            let mut latest_depth = 0u8;
            loop {
                let line = self.read_line().await?;
                let trimmed = line.trim();
                if trimmed.starts_with("info depth ") {
                    if let Some((depth, cp, mate)) = parse_info(trimmed) {
                        if depth >= latest_depth {
                            latest_depth = depth;
                            best = Some(EngineMove {
                                uci: String::new(),
                                cp,
                                mate,
                                depth,
                            });
                        }
                    }
                } else if let Some(rest) = trimmed.strip_prefix("bestmove ") {
                    let uci = rest
                        .split_whitespace()
                        .next()
                        .ok_or_else(|| EngineError::Protocol(trimmed.to_owned()))?;
                    if uci == "(none)" || uci == "0000" {
                        return Err(EngineError::Protocol(
                            "no move exists in this position".to_owned(),
                        ));
                    }
                    let mut result = best.unwrap_or(EngineMove {
                        uci: String::new(),
                        cp: 0,
                        mate: None,
                        depth: 0,
                    });
                    result.uci = uci.to_owned();
                    return Ok(result);
                }
            }
        })
        .await
        .map_err(|_| EngineError::Timeout)?
    }

    async fn ready(&mut self) -> Result<(), EngineError> {
        self.send("isready").await?;
        timeout(Duration::from_secs(10), async {
            loop {
                if self.read_line().await?.trim() == "readyok" {
                    return Ok(());
                }
            }
        })
        .await
        .map_err(|_| EngineError::Timeout)?
    }

    async fn send(&mut self, command: &str) -> Result<(), EngineError> {
        self.stdin.write_all(command.as_bytes()).await?;
        self.stdin.write_all(b"\n").await?;
        self.stdin.flush().await?;
        Ok(())
    }

    async fn read_line(&mut self) -> Result<String, EngineError> {
        let mut line = String::new();
        let bytes = self.stdout.read_line(&mut line).await?;
        if bytes == 0 {
            let status = self.child.try_wait().ok().flatten();
            return Err(EngineError::Protocol(format!(
                "engine closed its output{}",
                status
                    .map(|status| format!(" with status {status}"))
                    .unwrap_or_default()
            )));
        }
        Ok(line)
    }
}

/// Extracts depth and the principal score from a UCI info line.
fn parse_info(line: &str) -> Option<(u8, i32, Option<i32>)> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if let Some(index) = tokens.iter().position(|token| *token == "multipv") {
        if tokens.get(index + 1) != Some(&"1") {
            return None;
        }
    }
    let depth_index = tokens.iter().position(|token| *token == "depth")?;
    let depth = tokens.get(depth_index + 1)?.parse::<u8>().ok()?;
    let score_index = tokens.iter().position(|token| *token == "score")?;
    let kind = *tokens.get(score_index + 1)?;
    let value = tokens.get(score_index + 2)?.parse::<i32>().ok()?;
    match kind {
        "cp" => Some((depth, value, None)),
        "mate" => {
            let cp = if value >= 0 {
                100_000 - value.min(999)
            } else {
                -100_000 - value.max(-999)
            };
            Some((depth, cp, Some(value)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::parse_info;

    #[test]
    fn parses_centipawn_and_mate_scores() {
        assert_eq!(
            parse_info("info depth 14 seldepth 20 multipv 1 score cp 32 nodes 1000 pv e2e4"),
            Some((14, 32, None))
        );
        assert_eq!(
            parse_info("info depth 8 score mate -4 nodes 500 pv d8h4"),
            Some((8, -99_996, Some(-4)))
        );
        assert_eq!(parse_info("info string NNUE evaluation"), None);
    }
}
