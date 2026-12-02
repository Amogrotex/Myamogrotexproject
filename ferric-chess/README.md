# Ferric Chess

A complete, playable chess application with a **Rust backend** and a real **Stockfish UCI engine** connection. The browser interface is dependency-free and all chess artwork is served locally.

## Features

- Play as White, Black, or a randomly assigned color
- Five Stockfish strength levels, from Spark to Master
- Full legal move enforcement via [`shakmaty`](https://crates.io/crates/shakmaty)
- Castling, en passant, promotion, checkmate, stalemate, and draw detection
- Click/tap and drag-and-drop movement with legal destination hints
- Stockfish evaluation, mate scores, and search depth
- Engine-powered move hints
- Fast, time-bounded analysis with best-move highlighting and bounded server/client caches
- One-queue premove with click/drag support, legal revalidation, and automatic queen promotion
- Short, reduced-motion-aware piece movement animations
- Full-turn takebacks and board flipping
- Move history with position review and keyboard navigation
- Captured pieces and material score
- Copy or download standard PGN
- Polished, responsive desktop and mobile interface with bold, readable typography
- Green (`#739552`) and cream (`#ebecd0`) board with the requested Neo pieces
- Distraction-free focus mode that centers the board and remembers your preference
- Optional synthesized move sounds; no audio assets required

## Requirements

- Rust 1.85 or newer (stable recommended)
- Stockfish available on your `PATH`

### Install Stockfish

**Debian / Ubuntu**

```sh
sudo apt install stockfish
```

**macOS (Homebrew)**

```sh
brew install stockfish
```

**Windows**

Download Stockfish from the [official website](https://stockfishchess.org/download/) and either add its directory to `PATH` or set `STOCKFISH_BIN` to the executable path.

You can also point Ferric at any UCI-compatible Stockfish binary:

```sh
STOCKFISH_BIN=/path/to/stockfish cargo run
```

## Run

```sh
cd rust-stockfish-chess
cargo run --release
```

Open **http://localhost:3000**.

To use another port:

```sh
PORT=8080 cargo run --release
```

The server binds to `0.0.0.0`, so it also works in containers and remote preview environments.

## Test

```sh
cargo test
```

Tests cover initial move generation, illegal move rejection, SAN, fool's mate, checkmate state, takebacks, PGN generation, and UCI evaluation parsing.

## Controls

| Key | Action |
| --- | --- |
| `N` | Start a new game with the selected settings |
| `U` | Take back your last decision |
| `F` | Flip the board |
| `Z` | Toggle focus mode |
| `H` | Ask Stockfish for a hint |
| `A` | Run fast analysis on the current position |
| `←` / `→` | Review previous / next positions |
| `Esc` | Cancel a premove, exit focus mode, clear selection, or leave review mode |

During Stockfish's turn, click or drag one of your pieces and choose a destination to queue a premove. Right-click the board or press `Esc` to cancel it. The move is checked against the new legal position before it plays; an invalid premove is discarded, and a premoved pawn promotes to a queen.

## API

| Method | Endpoint | Purpose |
| --- | --- | --- |
| `GET` | `/api/state` | Current position and complete game state |
| `POST` | `/api/new` | New game: `{ "color": "white", "level": "casual" }` |
| `POST` | `/api/move` | Play a human move: `{ "uci": "e2e4" }` |
| `POST` | `/api/engine` | Ask Stockfish to play the engine's turn |
| `POST` | `/api/hint` | Analyze the human's current position |
| `POST` | `/api/analyze` | Fast evaluation, best move, timing, and cache status |
| `POST` | `/api/undo` | Return to the last human decision |
| `POST` | `/api/resign` | Resign the current game |
| `GET` | `/api/pgn` | Download the game as PGN |

Levels are `spark`, `casual`, `club`, `expert`, and `master`.

## Architecture

```text
Browser UI (HTML / CSS / JavaScript)
              │ JSON over HTTP
              ▼
       Axum web server (Rust)
          │             │
          ▼             ▼
 shakmaty rules     Stockfish process
 (legal moves,      (native UCI over
  SAN, outcomes)      stdin / stdout)
```

`src/game.rs` owns the game model and legal state transitions. `src/engine.rs` manages the persistent Stockfish child process, UCI synchronization, best-move searches, and evaluation parsing. `src/main.rs` exposes the HTTP API and serves the local frontend.

Ferric currently uses one in-memory game per server process, which is ideal for a local single-player app. Game state resets when the server restarts.

## Temporary public link with GitHub Actions

The repository includes [`.github/workflows/ferric-cloudflared.yml`](../.github/workflows/ferric-cloudflared.yml). Run **Ferric Chess Quick Tunnel** from the repository's **Actions** tab and optionally choose a keepalive period of 1–300 minutes.

The workflow builds the application on `ubuntu-latest`, installs Stockfish, starts the server on port 3000, and opens a **tokenless Cloudflare Quick Tunnel**. The temporary `https://…trycloudflare.com` URL is written to the job summary and to `ferric-tunnel.json` in the repository.

No GitHub personal access token or Cloudflare account token is stored in the workflow. Quick Tunnels are public and ephemeral: the URL changes on later runs and stops working when the job ends or is cancelled. Use Vercel, a server, or a named Cloudflare Tunnel for a persistent deployment.

## License and acknowledgements

Application code is available under the MIT License. Chess rules are provided by shakmaty; engine analysis by Stockfish (GPL-3.0). The **Neo** PNG piece artwork is bundled from [joshkat/lichess-neo-pieces](https://github.com/joshkat/lichess-neo-pieces). See `public/static/pieces/README.md` for the exact source and artwork notice.
