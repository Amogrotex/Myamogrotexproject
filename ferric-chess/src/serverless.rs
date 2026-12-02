use http::{Method, StatusCode};
use http_body_util::BodyExt;
use serde::Deserialize;
use serde_json::{json, Value};
use shakmaty::{san::SanPlus, uci::UciMove, Color, Position};
use vercel_runtime::{Error, Request, Response};

use crate::{
    game::{Actor, Evaluation, Game, HistoryEntry, Level},
    serverless_engine,
};

const ENGINE_NAME: &str = "Stockfish 17.1";

#[derive(Debug, Default, Deserialize)]
struct ApiRequest {
    color: Option<String>,
    level: Option<String>,
    uci: Option<String>,
    game: Option<Snapshot>,
}

#[derive(Debug, Clone, Deserialize)]
struct Snapshot {
    human_color: String,
    level: String,
    history: Vec<HistoryEntry>,
    reason: Option<String>,
    #[serde(default)]
    evaluation: Evaluation,
}

impl Snapshot {
    fn restore(&self) -> Result<Game, String> {
        let human_color = parse_color(&self.human_color)?;
        let level = Level::from_id(&self.level).ok_or_else(|| "Invalid saved level.".to_owned())?;
        let mut game = Game::new(human_color, level);
        for entry in &self.history {
            let result = match entry.actor {
                Actor::Human => game.apply_human_uci(&entry.uci),
                Actor::Engine => game.apply_engine_uci(&entry.uci),
            };
            result.map_err(|error| format!("Invalid saved game: {error}"))?;
        }
        if self.reason.as_deref() == Some("resignation") {
            game.resign();
        }
        game.restore_evaluation(self.evaluation);
        Ok(game)
    }
}

pub async fn handler(request: Request) -> Result<Response<String>, Error> {
    Ok(dispatch(request).await)
}

async fn dispatch(request: Request) -> Response<String> {
    let action = request
        .uri()
        .query()
        .and_then(|query| {
            query.split('&').find_map(|part| {
                let (key, value) = part.split_once('=')?;
                (key == "action").then_some(value.to_owned())
            })
        })
        .unwrap_or_else(|| "state".to_owned());
    let method = request.method().clone();
    let input = match parse_body(request).await {
        Ok(input) => input,
        Err(response) => return response,
    };

    match action.as_str() {
        "state" if method == Method::GET || method == Method::POST => match input.game {
            Some(snapshot) => restore_or_error(snapshot, |game| view_response(&game)),
            None => view_response(&Game::new(Color::White, Level::Casual)),
        },
        "new" if method == Method::POST => {
            let color = match input.color.as_deref().unwrap_or("white") {
                "white" => Color::White,
                "black" => Color::Black,
                _ => return bad_request("Choose White or Black."),
            };
            let level = match Level::from_id(input.level.as_deref().unwrap_or("casual")) {
                Some(level) => level,
                None => return bad_request("Choose a valid engine strength."),
            };
            view_response(&Game::new(color, level))
        }
        "move" if method == Method::POST => {
            let Some(uci) = input.uci else {
                return bad_request("A chess move is required.");
            };
            require_game(input.game, |mut game| match game.apply_human_uci(&uci) {
                Ok(_) => view_response(&game),
                Err(error) => bad_request(error.to_string()),
            })
        }
        "engine" if method == Method::POST => {
            require_game_async(input.game, |mut game| async move {
                if !game.is_active() {
                    return bad_request("This game has already ended.");
                }
                if game.current().turn() != game.engine_color() {
                    return bad_request("Stockfish has already moved.");
                }
                let mut engine = match serverless_engine::spawn().await {
                    Ok(engine) => engine,
                    Err(error) => return server_error(error.to_string()),
                };
                let result = match engine.best_move(&game.fen(), game.level).await {
                    Ok(result) => result,
                    Err(error) => return server_error(error.to_string()),
                };
                if let Err(error) = game.apply_engine_uci(&result.uci) {
                    return server_error(format!("Stockfish returned an illegal move: {error}"));
                }
                game.set_evaluation(result.cp, result.mate, result.depth);
                view_response(&game)
            })
            .await
        }
        "hint" | "analyze" if method == Method::POST => {
            require_game_async(input.game, |game| async move {
                if !game.is_active() || game.current().turn() != game.human_color {
                    return bad_request("Analysis and hints are available on your turn.");
                }
                let started = std::time::Instant::now();
                let mut engine = match serverless_engine::spawn().await {
                    Ok(engine) => engine,
                    Err(error) => return server_error(error.to_string()),
                };
                let hint = match engine.analyze(&game.fen()).await {
                    Ok(hint) => hint,
                    Err(error) => return server_error(error.to_string()),
                };
                let position = game.current();
                let parsed = match UciMove::from_ascii(hint.uci.as_bytes()) {
                    Ok(parsed) => parsed,
                    Err(_) => return server_error("Stockfish returned an invalid hint."),
                };
                let mv = match parsed.to_move(position) {
                    Ok(mv) => mv,
                    Err(_) => return server_error("Stockfish returned an illegal hint."),
                };
                let san = SanPlus::from_move(position.clone(), &mv).to_string();
                let (cp, mate) = if position.turn() == Color::Black {
                    (-hint.cp, hint.mate.map(|value| -value))
                } else {
                    (hint.cp, hint.mate)
                };
                let from = hint.uci.get(0..2).unwrap_or_default().to_owned();
                let to = hint.uci.get(2..4).unwrap_or_default().to_owned();
                json_response(
                    StatusCode::OK,
                    json!({
                        "uci": hint.uci,
                        "san": san,
                        "from": from,
                        "to": to,
                        "cp": cp,
                        "mate": mate,
                        "depth": hint.depth,
                        "cached": false,
                        "elapsed_ms": started.elapsed().as_millis() as u64,
                    }),
                )
            })
            .await
        }
        "undo" if method == Method::POST => {
            require_game(input.game, |mut game| match game.undo() {
                Ok(_) => view_response(&game),
                Err(error) => bad_request(error.to_string()),
            })
        }
        "resign" if method == Method::POST => require_game(input.game, |mut game| {
            if !game.is_active() {
                return bad_request("This game has already ended.");
            }
            game.resign();
            view_response(&game)
        }),
        "pgn" if method == Method::GET || method == Method::POST => {
            let pgn = match input.game {
                Some(snapshot) => match snapshot.restore() {
                    Ok(game) => game.pgn(ENGINE_NAME),
                    Err(error) => return bad_request(error),
                },
                None => Game::new(Color::White, Level::Casual).pgn(ENGINE_NAME),
            };
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "application/x-chess-pgn; charset=utf-8")
                .header(
                    "content-disposition",
                    "attachment; filename=ferric-game.pgn",
                )
                .header("cache-control", "no-store")
                .body(pgn)
                .expect("valid PGN response")
        }
        "state" | "new" | "move" | "engine" | "hint" | "analyze" | "undo" | "resign" | "pgn" => {
            json_response(
                StatusCode::METHOD_NOT_ALLOWED,
                json!({"error": "Method not allowed."}),
            )
        }
        _ => json_response(
            StatusCode::NOT_FOUND,
            json!({"error": "Unknown API action."}),
        ),
    }
}

async fn parse_body(request: Request) -> Result<ApiRequest, Response<String>> {
    let bytes = request
        .into_body()
        .collect()
        .await
        .map_err(|_| bad_request("Could not read the request body."))?
        .to_bytes();
    if bytes.is_empty() {
        return Ok(ApiRequest::default());
    }
    serde_json::from_slice(&bytes).map_err(|_| bad_request("Invalid JSON request body."))
}

fn parse_color(value: &str) -> Result<Color, String> {
    match value {
        "white" => Ok(Color::White),
        "black" => Ok(Color::Black),
        _ => Err("Invalid saved player color.".to_owned()),
    }
}

fn restore_or_error(
    snapshot: Snapshot,
    action: impl FnOnce(Game) -> Response<String>,
) -> Response<String> {
    match snapshot.restore() {
        Ok(game) => action(game),
        Err(error) => bad_request(error),
    }
}

fn require_game(
    snapshot: Option<Snapshot>,
    action: impl FnOnce(Game) -> Response<String>,
) -> Response<String> {
    match snapshot {
        Some(snapshot) => restore_or_error(snapshot, action),
        None => bad_request("A saved game is required."),
    }
}

async fn require_game_async<F, Fut>(snapshot: Option<Snapshot>, action: F) -> Response<String>
where
    F: FnOnce(Game) -> Fut,
    Fut: std::future::Future<Output = Response<String>>,
{
    let game = match snapshot {
        Some(snapshot) => match snapshot.restore() {
            Ok(game) => game,
            Err(error) => return bad_request(error),
        },
        None => return bad_request("A saved game is required."),
    };
    action(game).await
}

fn view_response(game: &Game) -> Response<String> {
    let mut value =
        serde_json::to_value(game.view(ENGINE_NAME)).expect("game state is serializable");
    value["serverless"] = Value::Bool(true);
    json_response(StatusCode::OK, value)
}

fn json_response(status: StatusCode, value: Value) -> Response<String> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json; charset=utf-8")
        .header("cache-control", "no-store")
        .body(value.to_string())
        .expect("valid JSON response")
}

fn bad_request(message: impl Into<String>) -> Response<String> {
    json_response(StatusCode::BAD_REQUEST, json!({"error": message.into()}))
}

fn server_error(message: impl Into<String>) -> Response<String> {
    json_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        json!({"error": message.into()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_and_validates_a_snapshot() {
        let snapshot: Snapshot = serde_json::from_value(json!({
            "human_color": "white",
            "level": "casual",
            "reason": null,
            "evaluation": {"cp": 25, "mate": null, "depth": 12},
            "history": [
                {"uci":"e2e4", "san":"e4", "fen":"ignored", "actor":"human"},
                {"uci":"e7e5", "san":"e5", "fen":"ignored", "actor":"engine"}
            ]
        }))
        .unwrap();
        let game = snapshot.restore().unwrap();
        assert_eq!(game.history.len(), 2);
        assert_eq!(game.evaluation().cp, 25);
        assert_eq!(game.current().turn(), Color::White);
    }

    #[test]
    fn rejects_an_illegal_saved_history() {
        let snapshot: Snapshot = serde_json::from_value(json!({
            "human_color": "white",
            "level": "casual",
            "reason": null,
            "history": [{"uci":"e2e5", "san":"bad", "fen":"bad", "actor":"human"}]
        }))
        .unwrap();
        assert!(snapshot.restore().is_err());
    }
}
