use std::{collections::HashMap, net::SocketAddr, sync::Arc, time::Instant};

use axum::{
    extract::State,
    http::{header, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use ferric_chess::{
    engine::{EngineError, EngineMove, Stockfish},
    game::{Game, GameError, GameView, Level},
};
use serde::{Deserialize, Serialize};
use shakmaty::{Color, Position};
use tokio::{net::TcpListener, sync::Mutex};
use tower_http::{services::ServeDir, trace::TraceLayer};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

struct Session {
    game: Game,
    engine: Stockfish,
    analysis_cache: HashMap<String, EngineMove>,
}

impl Session {
    async fn cached_analysis(&mut self, fen: &str) -> Result<(EngineMove, bool), EngineError> {
        if let Some(result) = self.analysis_cache.get(fen) {
            return Ok((result.clone(), true));
        }

        let result = self.engine.analyze(fen).await?;
        if self.analysis_cache.len() >= 64 {
            if let Some(oldest_key) = self.analysis_cache.keys().next().cloned() {
                self.analysis_cache.remove(&oldest_key);
            }
        }
        self.analysis_cache.insert(fen.to_owned(), result.clone());
        Ok((result, false))
    }
}

type SharedState = Arc<Mutex<Session>>;

#[derive(Debug, Deserialize)]
struct NewGameRequest {
    color: String,
    level: String,
}

#[derive(Debug, Deserialize)]
struct MoveRequest {
    uci: String,
}

#[derive(Debug, Serialize)]
struct AnalysisResponse {
    uci: String,
    san: String,
    from: String,
    to: String,
    cp: i32,
    mate: Option<i32>,
    depth: u8,
    cached: bool,
    elapsed_ms: u64,
}

#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }
}

impl From<GameError> for ApiError {
    fn from(error: GameError) -> Self {
        Self::bad_request(error.to_string())
    }
}

impl From<EngineError> for ApiError {
    fn from(error: EngineError) -> Self {
        tracing::error!(?error, "Stockfish request failed");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: error.to_string(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(serde_json::json!({ "error": self.message })),
        )
            .into_response()
    }
}

type ApiResult<T> = Result<T, ApiError>;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "ferric_chess=info,tower_http=info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    let engine = Stockfish::spawn().await?;
    let engine_name = engine.name.clone();
    let session = Session {
        game: Game::new(Color::White, Level::Casual),
        engine,
        analysis_cache: HashMap::new(),
    };
    let state = Arc::new(Mutex::new(session));

    let app = Router::new()
        .route("/", get(index))
        .route("/api/state", get(game_state))
        .route("/api/new", post(new_game))
        .route("/api/move", post(make_move))
        .route("/api/engine", post(engine_move))
        .route("/api/hint", post(analyze))
        .route("/api/analyze", post(analyze))
        .route("/api/undo", post(undo))
        .route("/api/resign", post(resign))
        .route("/api/pgn", get(download_pgn))
        .nest_service("/static", ServeDir::new("public/static"))
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let port = std::env::var("PORT")
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(3000);
    let address = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = TcpListener::bind(address).await?;
    tracing::info!(%address, %engine_name, "Ferric Chess is ready");
    println!("Ferric Chess → http://localhost:{port}");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    if tokio::signal::ctrl_c().await.is_ok() {
        tracing::info!("Shutting down Ferric Chess");
    }
}

async fn index() -> Html<&'static str> {
    Html(include_str!("../public/index.html"))
}

async fn game_state(State(state): State<SharedState>) -> Json<GameView> {
    let session = state.lock().await;
    Json(session.game.view(&session.engine.name))
}

async fn new_game(
    State(state): State<SharedState>,
    Json(request): Json<NewGameRequest>,
) -> ApiResult<Json<GameView>> {
    let color = match request.color.as_str() {
        "white" => Color::White,
        "black" => Color::Black,
        _ => return Err(ApiError::bad_request("Choose White or Black.")),
    };
    let level = Level::from_id(&request.level)
        .ok_or_else(|| ApiError::bad_request("Choose a valid engine strength."))?;

    let mut session = state.lock().await;
    session.engine.new_game().await?;
    session.game = Game::new(color, level);
    Ok(Json(session.game.view(&session.engine.name)))
}

async fn make_move(
    State(state): State<SharedState>,
    Json(request): Json<MoveRequest>,
) -> ApiResult<Json<GameView>> {
    let mut session = state.lock().await;
    session.game.apply_human_uci(&request.uci)?;
    Ok(Json(session.game.view(&session.engine.name)))
}

async fn engine_move(State(state): State<SharedState>) -> ApiResult<Json<GameView>> {
    let mut session = state.lock().await;
    if !session.game.is_active() {
        return Err(GameError::GameOver.into());
    }
    if session.game.current().turn() != session.game.engine_color() {
        return Err(ApiError::bad_request("Stockfish has already moved."));
    }

    let fen = session.game.fen();
    let level = session.game.level;
    let engine_move = session.engine.best_move(&fen, level).await?;
    session.game.apply_engine_uci(&engine_move.uci)?;
    session
        .game
        .set_evaluation(engine_move.cp, engine_move.mate, engine_move.depth);
    Ok(Json(session.game.view(&session.engine.name)))
}

async fn analyze(State(state): State<SharedState>) -> ApiResult<Json<AnalysisResponse>> {
    let mut session = state.lock().await;
    if !session.game.is_active() {
        return Err(GameError::GameOver.into());
    }
    if session.game.current().turn() != session.game.human_color {
        return Err(ApiError::bad_request(
            "Fast analysis is available on your turn.",
        ));
    }

    let fen = session.game.fen();
    let turn = session.game.current().turn();
    let started = Instant::now();
    let (result, cached) = session.cached_analysis(&fen).await?;
    let position = session.game.current();
    let parsed = shakmaty::uci::UciMove::from_ascii(result.uci.as_bytes())
        .map_err(|_| GameError::InvalidMove)?;
    let mv = parsed
        .to_move(position)
        .map_err(|_| GameError::IllegalMove)?;
    let san = shakmaty::san::SanPlus::from_move(position.clone(), &mv).to_string();
    let (cp, mate) = if turn == Color::Black {
        (-result.cp, result.mate.map(|value| -value))
    } else {
        (result.cp, result.mate)
    };

    Ok(Json(AnalysisResponse {
        from: result.uci.get(0..2).unwrap_or_default().to_owned(),
        to: result.uci.get(2..4).unwrap_or_default().to_owned(),
        uci: result.uci,
        san,
        cp,
        mate,
        depth: result.depth,
        cached,
        elapsed_ms: started.elapsed().as_millis() as u64,
    }))
}

async fn undo(State(state): State<SharedState>) -> ApiResult<Json<GameView>> {
    let mut session = state.lock().await;
    session.game.undo()?;
    Ok(Json(session.game.view(&session.engine.name)))
}

async fn resign(State(state): State<SharedState>) -> ApiResult<Json<GameView>> {
    let mut session = state.lock().await;
    if !session.game.is_active() {
        return Err(GameError::GameOver.into());
    }
    session.game.resign();
    Ok(Json(session.game.view(&session.engine.name)))
}

async fn download_pgn(State(state): State<SharedState>) -> Response {
    let session = state.lock().await;
    let pgn = session.game.pgn(&session.engine.name);
    (
        [
            (
                header::CONTENT_TYPE,
                "application/x-chess-pgn; charset=utf-8",
            ),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=ferric-game.pgn",
            ),
        ],
        pgn,
    )
        .into_response()
}
