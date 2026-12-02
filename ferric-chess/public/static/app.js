"use strict";

const LEVELS = [
  { id: "spark", name: "Spark", description: "A gentle introduction" },
  { id: "casual", name: "Casual", description: "Relaxed, forgiving play" },
  { id: "club", name: "Club", description: "A balanced challenge" },
  { id: "expert", name: "Expert", description: "Sharp and unforgiving" },
  { id: "master", name: "Master", description: "Maximum engine strength" },
];
const PIECE_NAMES = { p: "pawn", n: "knight", b: "bishop", r: "rook", q: "queen", k: "king" };
const PIECE_VALUES = { p: 1, n: 3, b: 3, r: 5, q: 9, k: 0 };
const $ = (id) => document.getElementById(id);

let game = null;
let orientation = "white";
let selectedColor = "white";
let selectedSquare = null;
let reviewPly = null;
let hintMove = null;
let premove = null;
let lastAnimatedMove = null;
let animationStartedAt = 0;
const analysisCache = new Map();
let pendingPromotions = [];
let busy = false;
let thinking = false;
let busyPurpose = "engine";
let soundEnabled = localStorage.getItem("ferric-sound") !== "off";
let focusMode = localStorage.getItem("ferric-focus") === "on";
let audioContext = null;

async function api(path, options = {}) {
  const requestPath = window.FERRIC_SERVERLESS && path.startsWith("/api/")
    ? `/api/game?action=${path.split("/").pop()}`
    : path;
  const response = await fetch(requestPath, {
    ...options,
    headers: { "Content-Type": "application/json", ...(options.headers || {}) },
  });
  const data = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(data.error || `Request failed (${response.status})`);
  return data;
}

function post(path, body) {
  const payload = body === undefined ? {} : { ...body };
  if (window.FERRIC_SERVERLESS && game && !payload.game && path !== "/api/new") payload.game = game;
  return api(path, { method: "POST", body: JSON.stringify(payload) });
}

function setGame(next) {
  game = next;
  if (!game.history.length) lastAnimatedMove = null;
  if (game.phase !== "active") premove = null;
  if (game.serverless) {
    window.FERRIC_SERVERLESS = true;
    try { localStorage.setItem("ferric-vercel-game", JSON.stringify(game)); } catch (_) { /* Storage is optional. */ }
  }
  $("engine-online").className = "engine-online connected";
  $("engine-online-text").textContent = `${game.engine_name} connected`;
  render();
}

function render() {
  if (!game) return;
  renderBoard();
  renderGameMeta();
  renderHistory();
  renderCaptured();
  updateControls();
}

function displayedFen() {
  if (reviewPly === null) return game.fen;
  if (reviewPly === 0) return game.initial_fen;
  return game.history[reviewPly - 1]?.fen || game.fen;
}

function displayedLastMove() {
  if (reviewPly === null) return game.last_move;
  if (!reviewPly) return null;
  const entry = game.history[reviewPly - 1];
  return entry ? { from: entry.uci.slice(0, 2), to: entry.uci.slice(2, 4) } : null;
}

function parseBoard(fen) {
  const pieces = {};
  const rows = fen.split(" ")[0].split("/");
  rows.forEach((row, rowIndex) => {
    let file = 0;
    for (const symbol of row) {
      if (/\d/.test(symbol)) file += Number(symbol);
      else {
        const square = `${String.fromCharCode(97 + file)}${8 - rowIndex}`;
        pieces[square] = symbol;
        file += 1;
      }
    }
  });
  return pieces;
}

function canInteract() {
  return game && !busy && reviewPly === null && game.phase === "active" && game.turn === game.human_color;
}

function canPremove() {
  const engineSearchActive = !busy || (thinking && busyPurpose === "engine");
  return game && engineSearchActive && reviewPly === null && game.phase === "active" && game.turn === game.engine_color;
}

function canMoveOrPremove() {
  return canInteract() || canPremove();
}

function boardPoint(square) {
  const file = square.charCodeAt(0) - 97;
  const rank = Number(square[1]) - 1;
  return orientation === "white" ? { row: 7 - rank, col: file } : { row: rank, col: 7 - file };
}

function moveAnimationDelta(from, to) {
  const source = boardPoint(from);
  const target = boardPoint(to);
  return {
    x: ((source.col - target.col) * 100 / 0.9).toFixed(2),
    y: ((source.row - target.row) * 100 / 0.9).toFixed(2),
  };
}

function isOwnPiece(piece) {
  if (!piece || !game) return false;
  return game.human_color === "white" ? piece === piece.toUpperCase() : piece === piece.toLowerCase();
}

function renderBoard() {
  const pieces = parseBoard(displayedFen());
  const legal = canInteract()
    ? game.legal_moves.filter((move) => move.from === selectedSquare)
    : [];
  const destinations = new Map();
  legal.forEach((move) => {
    const targetPiece = pieces[move.to];
    const sourcePiece = pieces[move.from];
    const enPassant = sourcePiece?.toLowerCase() === "p" && !targetPiece && move.from[0] !== move.to[0];
    destinations.set(move.to, Boolean(targetPiece || enPassant));
  });
  const lastMove = displayedLastMove();
  const checkSquare = reviewPly === null ? game.check_square : null;
  const liveLastMove = reviewPly === null ? game.last_move : null;
  const animationKey = liveLastMove ? `${game.history.length}:${liveLastMove.uci}:${game.fen}` : null;
  const newAnimation = animationKey && animationKey !== lastAnimatedMove;
  if (newAnimation) {
    lastAnimatedMove = animationKey;
    animationStartedAt = performance.now();
  }
  const animationIsVisible = animationKey && (newAnimation || performance.now() - animationStartedAt < 170);
  const animateMove = animationIsVisible ? liveLastMove : null;
  const animationDelta = animateMove ? moveAnimationDelta(animateMove.from, animateMove.to) : null;
  let html = "";

  for (let row = 0; row < 8; row += 1) {
    for (let col = 0; col < 8; col += 1) {
      const file = orientation === "white" ? col : 7 - col;
      const rank = orientation === "white" ? 7 - row : row;
      const square = `${String.fromCharCode(97 + file)}${rank + 1}`;
      const piece = pieces[square];
      const shade = (file + rank) % 2 === 0 ? "dark" : "light";
      const classes = ["square", shade];
      if (square === selectedSquare) classes.push("selected");
      if (square === lastMove?.from || square === lastMove?.to) classes.push("last-move");
      if (destinations.has(square)) classes.push("legal");
      if (destinations.get(square)) classes.push("capture");
      if (square === checkSquare) classes.push("in-check");
      if (square === hintMove?.from || square === hintMove?.to) classes.push("hint-square");
      if (square === premove?.from || square === premove?.to) classes.push("premove-square");
      if (canMoveOrPremove() && isOwnPiece(piece)) classes.push("own-piece");

      const labels = [];
      if (col === 0) labels.push(`<span class="coord rank">${rank + 1}</span>`);
      if (row === 7) labels.push(`<span class="coord file">${String.fromCharCode(97 + file)}</span>`);
      const pieceName = piece ? `${piece === piece.toUpperCase() ? "white" : "black"} ${PIECE_NAMES[piece.toLowerCase()]}` : "empty";
      const legalLabel = destinations.has(square) ? ", legal destination" : "";
      const premoveLabel = square === premove?.from || square === premove?.to ? ", premove queued" : "";
      const draggable = canMoveOrPremove() && isOwnPiece(piece) ? "true" : "false";
      const animatePiece = animateMove && square === animateMove.to;
      const pieceClass = animatePiece ? "piece just-moved" : "piece";
      const pieceStyle = animatePiece ? ` style="--move-x:${animationDelta.x}%;--move-y:${animationDelta.y}%"` : "";
      const image = piece
        ? `<img class="${pieceClass}"${pieceStyle} src="/static/pieces/${piece === piece.toUpperCase() ? "w" : "b"}${piece.toLowerCase()}.png" alt="" draggable="false">`
        : "";
      html += `<button type="button" role="gridcell" class="${classes.join(" ")}" data-square="${square}" draggable="${draggable}" aria-label="${square}, ${pieceName}${legalLabel}${premoveLabel}">${image}${labels.join("")}</button>`;
    }
  }
  $("board").innerHTML = html;
  $("board").setAttribute("aria-label", `Chess board, ${orientation} at bottom${reviewPly !== null ? ", review mode" : ""}${premove ? ", premove queued" : ""}`);
}

function renderGameMeta() {
  const reviewing = reviewPly !== null;
  const active = game.phase === "active";
  const humanTurn = game.turn === game.human_color;
  let status = "Your turn";
  let substatus = `${capitalize(game.turn)} to move`;
  let engineStatus = game.level_description;
  let humanStatus = humanTurn ? "Your turn to move" : "Waiting for Stockfish";
  let tip = "Select a piece to see its legal moves.";

  if (!active) {
    const draw = !game.winner;
    const humanWon = game.winner === game.human_color;
    status = draw ? "Game drawn" : humanWon ? "Victory is yours." : "Stockfish wins";
    const reason = game.reason || "game over";
    substatus = draw
      ? `Draw by ${reason} · ${game.result}`
      : `${humanWon ? "You" : "Stockfish"} won by ${reason} · ${game.result}`;
    engineStatus = humanWon ? "A well-played game" : "Good game — play again?";
    humanStatus = humanWon ? "A beautiful finish" : "Every game is a lesson";
    tip = "Game complete. Start a new game or review the moves.";
  } else if (thinking) {
    const analyzing = busyPurpose === "analyze";
    const hinting = busyPurpose === "hint";
    status = analyzing ? "Fast analysis" : hinting ? "Finding an idea" : "Stockfish is thinking";
    substatus = analyzing || hinting ? "Searching the current position" : `${game.level_name} strength · depth in progress`;
    engineStatus = analyzing ? "Running an optimized search" : hinting ? "Analyzing your position" : "Calculating the best reply";
    humanStatus = analyzing || hinting ? "A suggestion is on its way" : "Waiting for Stockfish";
    tip = analyzing ? "Fast analysis uses a bounded search and position cache." : "Stockfish is searching the position…";
  } else if (humanTurn && game.in_check) {
    status = "Your king is in check";
    substatus = "Find a legal move to escape check";
    humanStatus = "In check — choose carefully";
    tip = "Only moves that get your king out of check are shown.";
  } else if (!humanTurn) {
    status = "Stockfish to move";
    substatus = "The engine is preparing its reply";
  }

  if (game.history.length === 0 && active && humanTurn) humanStatus = "Make the first move";
  if (reviewing) {
    status = "Reviewing game";
    substatus = `Position ${reviewPly} of ${game.history.length} · return to live to play`;
    tip = "Review mode · use the left and right arrow keys to navigate.";
  }
  if (premove && active && !reviewing) {
    humanStatus = `Premove queued: ${premove.from} → ${premove.to}`;
    tip = "Premove ready · right-click or press Esc to cancel.";
  }

  $("game-status").textContent = status;
  $("game-substatus").textContent = substatus;
  $("engine-player-status").textContent = engineStatus;
  $("human-player-status").textContent = humanStatus;
  $("interaction-tip").textContent = tip;
  $("engine-player-name").textContent = game.engine_name;
  $("level-badge").textContent = game.level_name.toUpperCase();
  $("human-color-badge").textContent = game.human_color.toUpperCase();
  $("turn-dot").className = `turn-dot${thinking ? " thinking" : !active ? " over" : ""}`;
  $("thinking-dots").hidden = !thinking;
  $("busy-indicator").hidden = !thinking;
  if (thinking) {
    const busyLabel = busyPurpose === "analyze" ? "RUNNING FAST ANALYSIS" : busyPurpose === "hint" ? "SEARCHING FOR A HINT" : "STOCKFISH IS THINKING";
    $("busy-indicator").innerHTML = `<span></span>${busyLabel}`;
  }
  $("review-banner").hidden = !reviewing;
  if (reviewing) {
    $("review-label").textContent = reviewPly === 0
      ? "Starting position"
      : `Reviewing ${Math.ceil(reviewPly / 2)}. ${game.history[reviewPly - 1]?.san || ""}`;
  }
  renderEvaluation();
}

function renderEvaluation() {
  const evaluation = game.evaluation;
  let whiteShare;
  if (evaluation.mate !== null && evaluation.mate !== undefined) {
    whiteShare = evaluation.mate > 0 ? 100 : 0;
  } else {
    whiteShare = 100 / (1 + Math.pow(10, -evaluation.cp / 400));
    whiteShare = Math.max(3, Math.min(97, whiteShare));
  }
  $("eval-white").style.height = `${whiteShare}%`;
  $("eval-value").textContent = shortEvaluation(evaluation);
  $("evaluation-detail").textContent = longEvaluation(evaluation);
  $("eval-depth").textContent = evaluation.depth
    ? `Depth ${evaluation.depth} · White perspective`
    : game.history.length ? "Awaiting engine search" : "Starting position";
}

function shortEvaluation(evaluation) {
  if (evaluation.mate !== null && evaluation.mate !== undefined) return `#${Math.abs(evaluation.mate)}`;
  const value = evaluation.cp / 100;
  return `${value > 0 ? "+" : ""}${value.toFixed(1)}`;
}

function longEvaluation(evaluation) {
  if (evaluation.mate !== null && evaluation.mate !== undefined) {
    return `${evaluation.mate > 0 ? "+" : "−"}M${Math.abs(evaluation.mate)}`;
  }
  const value = evaluation.cp / 100;
  return `${value > 0 ? "+" : value < 0 ? "−" : ""}${Math.abs(value).toFixed(2)}`;
}

function renderHistory() {
  const list = $("move-list");
  $("move-count").textContent = game.history.length;
  if (!game.history.length) {
    list.innerHTML = `<div class="empty-history" id="empty-history"><img src="/static/pieces/wn.png" alt=""><strong>Every game tells a story.</strong><span>Your moves will appear here.</span></div>`;
  } else {
    let html = "";
    for (let index = 0; index < game.history.length; index += 2) {
      const white = game.history[index];
      const black = game.history[index + 1];
      html += `<div class="move-row"><span class="move-number">${index / 2 + 1}.</span>${moveButton(white, index)}${black ? moveButton(black, index + 1) : `<span class="move-placeholder">…</span>`}</div>`;
    }
    list.innerHTML = html;
  }
  if (reviewPly === null) requestAnimationFrame(() => { list.scrollTop = list.scrollHeight; });
  $("review-prev").disabled = busy || game.history.length === 0;
  $("review-next").disabled = busy || reviewPly === null;
}

function moveButton(entry, index) {
  return `<button class="move-button${reviewPly === index + 1 ? " active" : ""}" data-ply="${index + 1}" type="button" aria-label="Review ${entry.san}">${entry.san}</button>`;
}

function renderCaptured() {
  const pieces = Object.values(parseBoard(game.fen));
  const initial = { p: 8, n: 2, b: 2, r: 2, q: 1 };
  const remaining = {
    white: { p: 0, n: 0, b: 0, r: 0, q: 0 },
    black: { p: 0, n: 0, b: 0, r: 0, q: 0 },
  };
  const material = { white: 0, black: 0 };
  pieces.forEach((piece) => {
    const color = piece === piece.toUpperCase() ? "white" : "black";
    const role = piece.toLowerCase();
    if (role !== "k") {
      remaining[color][role] += 1;
      material[color] += PIECE_VALUES[role];
    }
  });

  const human = game.human_color;
  const engine = game.engine_color;
  const humanCaptured = missingPieces(engine, remaining[engine], initial);
  const engineCaptured = missingPieces(human, remaining[human], initial);
  $("human-captured").innerHTML = capturedImages(humanCaptured, engine);
  $("engine-captured").innerHTML = capturedImages(engineCaptured, human);
  const humanAdvantage = material[human] - material[engine];
  $("human-material").textContent = humanAdvantage > 0 ? `+${humanAdvantage}` : "";
  $("engine-material").textContent = humanAdvantage < 0 ? `+${Math.abs(humanAdvantage)}` : "";
}

function missingPieces(color, counts, initial) {
  const result = [];
  ["q", "r", "b", "n", "p"].forEach((role) => {
    for (let i = 0; i < Math.max(0, initial[role] - counts[role]); i += 1) result.push(role);
  });
  return result;
}

function capturedImages(roles, capturedColor) {
  const prefix = capturedColor === "white" ? "w" : "b";
  return roles.map((role) => `<img src="/static/pieces/${prefix}${role}.png" alt="${capturedColor} ${PIECE_NAMES[role]}" title="${capturedColor} ${PIECE_NAMES[role]}">`).join("");
}

function updateControls() {
  const active = game.phase === "active";
  const live = reviewPly === null;
  $("undo-button").disabled = busy || !game.can_undo;
  $("hint-button").disabled = busy || !active || !live || game.turn !== game.human_color;
  $("analyze-button").disabled = busy || !active || !live || game.turn !== game.human_color;
  $("resign-button").disabled = busy || !active || !live;
  $("flip-button").disabled = false;
  $("new-game-button").disabled = busy;
  $("level-range").disabled = busy;
  document.querySelectorAll(".side-option").forEach((button) => { button.disabled = busy; });
}

async function initialize() {
  updateFocusMode();
  updateLevelCopy();
  updateSoundButton();
  bindEvents();
  try {
    const remote = await api("/api/state");
    let state = remote;
    if (remote.serverless) {
      window.FERRIC_SERVERLESS = true;
      const saved = readSavedGame();
      if (saved) {
        try {
          state = await post("/api/state", { game: saved });
        } catch (_) {
          localStorage.removeItem("ferric-vercel-game");
          showToast("Your previous saved game was invalid, so a fresh board was loaded.", true);
        }
      }
    }
    orientation = state.human_color;
    setGame(state);
    $("board-loading").hidden = true;
    if (state.phase === "active" && state.turn === state.engine_color) await resumeEngine();
  } catch (error) {
    $("engine-online").className = "engine-online error";
    $("engine-online-text").textContent = "Engine unavailable";
    $("board-loading").innerHTML = `<span class="loader-knight"><img src="/static/pieces/wn.png" alt=""></span><strong>Could not connect to the game</strong><span>${escapeHtml(error.message)}</span>`;
    showToast(error.message, true);
  }
}

async function startNewGame() {
  if (busy) return;
  closeDialogs();
  clearPremove();
  busy = true;
  thinking = false;
  selectedSquare = null;
  reviewPly = null;
  hintMove = null;
  updateControls();
  try {
    const color = selectedColor === "random" ? (Math.random() < 0.5 ? "white" : "black") : selectedColor;
    const level = LEVELS[Number($("level-range").value)].id;
    const state = await post("/api/new", { color, level });
    orientation = color;
    setGame(state);
    playTone(340, 0.055);
    if (state.turn === state.engine_color) {
      thinking = true;
      busyPurpose = "engine";
      render();
      const replied = await post("/api/engine");
      playMoveSound(replied.history.at(-1)?.san);
      setGame(replied);
    }
  } catch (error) {
    showToast(error.message, true);
  } finally {
    busy = false;
    thinking = false;
    render();
  }
  await playQueuedPremove();
}

async function resumeEngine() {
  if (!game || busy || game.turn !== game.engine_color || game.phase !== "active") return;
  busy = true;
  thinking = true;
  busyPurpose = "engine";
  render();
  try {
    const state = await post("/api/engine");
    playMoveSound(state.history.at(-1)?.san);
    setGame(state);
  } catch (error) {
    showToast(error.message, true);
  } finally {
    busy = false;
    thinking = false;
    render();
  }
  await playQueuedPremove();
}

async function performMove(uci) {
  if (!canInteract()) return;
  busy = true;
  selectedSquare = null;
  hintMove = null;
  reviewPly = null;
  render();
  try {
    let state = await post("/api/move", { uci });
    playMoveSound(state.history.at(-1)?.san);
    setGame(state);
    if (state.phase === "active" && state.turn === state.engine_color) {
      thinking = true;
      busyPurpose = "engine";
      render();
      state = await post("/api/engine");
      playMoveSound(state.history.at(-1)?.san);
      setGame(state);
    }
  } catch (error) {
    showToast(error.message, true);
  } finally {
    busy = false;
    thinking = false;
    selectedSquare = null;
    render();
  }
  await playQueuedPremove();
}

function chooseDestination(from, to) {
  if (canPremove()) {
    queuePremove(from, to);
    return;
  }
  if (!canInteract()) return;
  const candidates = game.legal_moves.filter((move) => move.from === from && move.to === to);
  if (!candidates.length) {
    selectedSquare = isOwnPiece(parseBoard(game.fen)[to]) ? to : null;
    renderBoard();
    return;
  }
  if (candidates.some((move) => move.promotion)) {
    pendingPromotions = candidates;
    showPromotionChoices();
  } else {
    performMove(candidates[0].uci);
  }
}

function handleSquareClick(square) {
  if (canPremove()) {
    handlePremoveClick(square);
    return;
  }
  if (!canInteract()) return;
  const pieces = parseBoard(game.fen);
  const own = isOwnPiece(pieces[square]);
  hintMove = null;
  if (!selectedSquare) {
    if (own) selectedSquare = square;
  } else if (selectedSquare === square) {
    selectedSquare = null;
  } else {
    const candidates = game.legal_moves.filter((move) => move.from === selectedSquare && move.to === square);
    if (candidates.length) {
      chooseDestination(selectedSquare, square);
      return;
    }
    selectedSquare = own ? square : null;
  }
  renderBoard();
}

function clearPremove() {
  premove = null;
}

function cancelPremove(announce = false) {
  if (!premove) return;
  clearPremove();
  selectedSquare = null;
  render();
  if (announce) showToast("Premove cancelled.");
}

function queuePremove(from, to) {
  const pieces = parseBoard(game.fen);
  if (!isOwnPiece(pieces[from]) || from === to) return;
  if (isOwnPiece(pieces[to])) {
    selectedSquare = to;
    render();
    return;
  }
  premove = { from, to };
  selectedSquare = null;
  hintMove = null;
  render();
  playTone(360, 0.035);
  showToast(`Premove set: ${from} → ${to}`);
}

function handlePremoveClick(square) {
  const pieces = parseBoard(game.fen);
  if (premove) {
    const clickedQueuedMove = square === premove.from || square === premove.to;
    clearPremove();
    selectedSquare = null;
    if (clickedQueuedMove) {
      render();
      return;
    }
  }

  const own = isOwnPiece(pieces[square]);
  hintMove = null;
  if (!selectedSquare) {
    if (own) selectedSquare = square;
  } else if (selectedSquare === square) {
    selectedSquare = null;
  } else if (own) {
    selectedSquare = square;
  } else {
    queuePremove(selectedSquare, square);
    return;
  }
  render();
}

async function playQueuedPremove() {
  if (!premove || !canInteract()) return;
  const queued = premove;
  premove = null;
  const candidates = game.legal_moves.filter((move) => move.from === queued.from && move.to === queued.to);
  if (!candidates.length) {
    render();
    showToast("Premove cancelled — it is no longer legal.", true);
    playTone(150, 0.06);
    return;
  }

  const move = candidates.find((candidate) => candidate.promotion === "q") || candidates[0];
  showToast(`Playing premove: ${queued.from} → ${queued.to}${move.promotion ? " · auto-queen" : ""}`);
  await performMove(move.uci);
}

function showPromotionChoices() {
  const prefix = game.human_color === "white" ? "w" : "b";
  const order = ["q", "r", "b", "n"];
  $("promotion-options").innerHTML = order.map((role) => {
    const move = pendingPromotions.find((candidate) => candidate.promotion === role);
    return `<button class="promotion-option" data-uci="${move?.uci || ""}" type="button" aria-label="Promote to ${PIECE_NAMES[role]}"><img src="/static/pieces/${prefix}${role}.png" alt="${PIECE_NAMES[role]}"></button>`;
  }).join("");
  $("promotion-dialog").showModal();
}

async function takeBack() {
  if (busy || !game?.can_undo) return;
  clearPremove();
  busy = true;
  selectedSquare = null;
  hintMove = null;
  reviewPly = null;
  updateControls();
  try {
    const state = await post("/api/undo");
    setGame(state);
    playTone(260, 0.06);
    showToast("Your last decision was taken back.");
  } catch (error) {
    showToast(error.message, true);
  } finally {
    busy = false;
    render();
  }
}

async function requestHint() {
  if (!canInteract() || game.turn !== game.human_color) return;
  busy = true;
  thinking = true;
  busyPurpose = "hint";
  selectedSquare = null;
  hintMove = null;
  render();
  try {
    const hint = await post("/api/hint");
    hintMove = { from: hint.from, to: hint.to };
    showToast(`Stockfish suggests ${hint.san}`);
    playTone(510, 0.07);
  } catch (error) {
    showToast(error.message, true);
  } finally {
    busy = false;
    thinking = false;
    render();
  }
}

async function requestAnalysis() {
  if (!canInteract() || game.turn !== game.human_color) return;
  const cacheKey = game.fen;
  const cached = analysisCache.get(cacheKey);
  busy = true;
  thinking = true;
  busyPurpose = "analyze";
  selectedSquare = null;
  hintMove = null;
  clearPremove();
  render();
  try {
    let result;
    if (cached) {
      result = { ...cached, cached: true, elapsed_ms: 0 };
    } else {
      result = await post("/api/analyze");
      if (analysisCache.size >= 32) analysisCache.delete(analysisCache.keys().next().value);
      analysisCache.set(cacheKey, { ...result });
    }
    hintMove = { from: result.from, to: result.to };
    game.evaluation = { cp: result.cp, mate: result.mate, depth: result.depth };
    const timing = result.cached ? "cached" : `${result.elapsed_ms} ms`;
    showToast(`Fast analysis: ${longEvaluation(result)} · best ${result.san} · depth ${result.depth} · ${timing}`);
    playTone(540, 0.06);
  } catch (error) {
    showToast(error.message, true);
  } finally {
    busy = false;
    thinking = false;
    render();
  }
}

function flipBoard() {
  if (!game) return;
  orientation = orientation === "white" ? "black" : "white";
  renderBoard();
}

function reviewPrevious() {
  if (!game?.history.length || busy) return;
  clearPremove();
  reviewPly = reviewPly === null ? game.history.length - 1 : Math.max(0, reviewPly - 1);
  selectedSquare = null;
  hintMove = null;
  render();
}

function reviewNext() {
  if (reviewPly === null || busy) return;
  reviewPly += 1;
  if (reviewPly >= game.history.length) reviewPly = null;
  render();
}

function backToLive() {
  reviewPly = null;
  selectedSquare = null;
  render();
}

async function resignGame() {
  if (busy || game.phase !== "active") return;
  clearPremove();
  $("resign-dialog").close();
  busy = true;
  try {
    const state = await post("/api/resign");
    setGame(state);
    playTone(150, 0.16);
  } catch (error) {
    showToast(error.message, true);
  } finally {
    busy = false;
    render();
  }
}

async function fetchPgn() {
  const options = window.FERRIC_SERVERLESS
    ? {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ game }),
      }
    : {};
  const path = window.FERRIC_SERVERLESS ? "/api/game?action=pgn" : "/api/pgn";
  const response = await fetch(path, options);
  if (!response.ok) {
    const data = await response.json().catch(() => ({}));
    throw new Error(data.error || "Could not export this game.");
  }
  return response.text();
}

async function copyPgn() {
  try {
    const pgn = await fetchPgn();
    if (navigator.clipboard?.writeText) await navigator.clipboard.writeText(pgn);
    else fallbackCopy(pgn);
    showToast("PGN copied to your clipboard.");
  } catch (error) {
    showToast(error.message, true);
  }
}

async function downloadPgn(event) {
  if (!window.FERRIC_SERVERLESS) return;
  event.preventDefault();
  try {
    const pgn = await fetchPgn();
    const url = URL.createObjectURL(new Blob([pgn], { type: "application/x-chess-pgn" }));
    const link = document.createElement("a");
    link.href = url;
    link.download = "ferric-game.pgn";
    document.body.appendChild(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  } catch (error) {
    showToast(error.message, true);
  }
}

function fallbackCopy(text) {
  const area = document.createElement("textarea");
  area.value = text;
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.appendChild(area);
  area.select();
  document.execCommand("copy");
  area.remove();
}

function bindEvents() {
  $("board").addEventListener("click", (event) => {
    const square = event.target.closest(".square")?.dataset.square;
    if (square) handleSquareClick(square);
  });
  $("board").addEventListener("contextmenu", (event) => {
    if (!premove) return;
    event.preventDefault();
    cancelPremove(true);
  });
  $("board").addEventListener("dragstart", (event) => {
    const button = event.target.closest(".square");
    if (!button || !canMoveOrPremove() || button.getAttribute("draggable") !== "true") {
      event.preventDefault();
      return;
    }
    const square = button.dataset.square;
    clearPremove();
    selectedSquare = square;
    hintMove = null;
    button.classList.add("dragging", "selected");
    event.dataTransfer.effectAllowed = "move";
    event.dataTransfer.setData("text/plain", square);
    const image = button.querySelector(".piece");
    if (image) event.dataTransfer.setDragImage(image, image.width / 2, image.height / 2);
  });
  $("board").addEventListener("dragover", (event) => {
    const target = event.target.closest(".square")?.dataset.square;
    if (!target || !selectedSquare || !canMoveOrPremove()) return;
    if (canPremove() || game.legal_moves.some((move) => move.from === selectedSquare && move.to === target)) {
      event.preventDefault();
      event.dataTransfer.dropEffect = "move";
    }
  });
  $("board").addEventListener("drop", (event) => {
    event.preventDefault();
    const target = event.target.closest(".square")?.dataset.square;
    const source = event.dataTransfer.getData("text/plain") || selectedSquare;
    if (source && target) chooseDestination(source, target);
  });
  $("board").addEventListener("dragend", () => {
    selectedSquare = null;
    renderBoard();
  });

  $("move-list").addEventListener("click", (event) => {
    const button = event.target.closest("[data-ply]");
    if (!button || busy) return;
    reviewPly = Number(button.dataset.ply);
    selectedSquare = null;
    hintMove = null;
    render();
  });
  $("review-prev").addEventListener("click", reviewPrevious);
  $("review-next").addEventListener("click", reviewNext);
  $("back-to-live").addEventListener("click", backToLive);
  $("new-game-button").addEventListener("click", startNewGame);
  $("undo-button").addEventListener("click", takeBack);
  $("hint-button").addEventListener("click", requestHint);
  $("analyze-button").addEventListener("click", requestAnalysis);
  $("flip-button").addEventListener("click", flipBoard);
  $("resign-button").addEventListener("click", () => $("resign-dialog").showModal());
  $("confirm-resign").addEventListener("click", resignGame);
  $("copy-pgn-button").addEventListener("click", copyPgn);
  $("download-pgn-button").addEventListener("click", downloadPgn);
  $("help-button").addEventListener("click", () => $("help-dialog").showModal());
  $("focus-button").addEventListener("click", toggleFocusMode);
  $("sound-button").addEventListener("click", () => {
    soundEnabled = !soundEnabled;
    localStorage.setItem("ferric-sound", soundEnabled ? "on" : "off");
    updateSoundButton();
    if (soundEnabled) playTone(400, 0.05);
  });
  $("level-range").addEventListener("input", updateLevelCopy);
  document.querySelectorAll(".side-option").forEach((button) => {
    button.addEventListener("click", () => {
      selectedColor = button.dataset.color;
      document.querySelectorAll(".side-option").forEach((option) => {
        const active = option === button;
        option.classList.toggle("active", active);
        option.setAttribute("aria-pressed", String(active));
      });
    });
  });
  $("promotion-options").addEventListener("click", (event) => {
    const uci = event.target.closest("[data-uci]")?.dataset.uci;
    if (!uci) return;
    $("promotion-dialog").close();
    pendingPromotions = [];
    performMove(uci);
  });
  $("cancel-promotion").addEventListener("click", () => $("promotion-dialog").close());
  $("promotion-dialog").addEventListener("close", () => {
    pendingPromotions = [];
    selectedSquare = null;
    if (game) renderBoard();
  });
  document.querySelectorAll("[data-close]").forEach((button) => {
    button.addEventListener("click", () => $(button.dataset.close).close());
  });
  document.querySelectorAll("dialog").forEach((dialog) => {
    dialog.addEventListener("click", (event) => {
      if (event.target === dialog) dialog.close();
    });
  });
  document.addEventListener("keydown", (event) => {
    if (event.metaKey || event.ctrlKey || event.altKey || event.target.matches("input, textarea")) return;
    if (document.querySelector("dialog[open]")) return;
    const key = event.key.toLowerCase();
    if (key === "z") { event.preventDefault(); toggleFocusMode(); return; }
    if (!game) return;
    if (key === "n") { event.preventDefault(); startNewGame(); }
    else if (key === "u") { event.preventDefault(); takeBack(); }
    else if (key === "f") { event.preventDefault(); flipBoard(); }
    else if (key === "h") { event.preventDefault(); requestHint(); }
    else if (key === "a") { event.preventDefault(); requestAnalysis(); }
    else if (event.key === "ArrowLeft") { event.preventDefault(); reviewPrevious(); }
    else if (event.key === "ArrowRight") { event.preventDefault(); reviewNext(); }
    else if (event.key === "Escape") {
      if (premove) { event.preventDefault(); cancelPremove(true); return; }
      if (focusMode) setFocusMode(false);
      selectedSquare = null;
      hintMove = null;
      backToLive();
    }
  });
}

function updateLevelCopy() {
  const range = $("level-range");
  const index = Number(range.value);
  const level = LEVELS[index];
  $("level-name").textContent = level.name;
  $("level-description").textContent = level.description;
  $("level-number").textContent = `0${index + 1} / 05`;
  range.style.setProperty("--range-progress", `${index * 25}%`);
  range.setAttribute("aria-valuetext", `${level.name}: ${level.description}`);
}

function updateFocusMode() {
  document.body.classList.toggle("focus-mode", focusMode);
  const button = $("focus-button");
  const label = focusMode ? "Exit focus" : "Focus mode";
  button.innerHTML = `<svg class="icon"><use href="#i-${focusMode ? "focus-exit" : "focus"}"/></svg><span class="focus-label">${label}</span><span class="keycap">Z</span>`;
  button.setAttribute("aria-pressed", String(focusMode));
  button.setAttribute("aria-label", focusMode ? "Exit focus mode" : "Enter focus mode");
  button.title = focusMode ? "Exit focus mode (Z or Esc)" : "Enter focus mode (Z)";
}

function setFocusMode(enabled) {
  focusMode = enabled;
  updateFocusMode();
  try { localStorage.setItem("ferric-focus", focusMode ? "on" : "off"); } catch (_) { /* Storage is optional. */ }
  showToast(focusMode ? "Focus mode on. Press Z or Esc to exit." : "Focus mode off.");
}

function toggleFocusMode() {
  setFocusMode(!focusMode);
}

function updateSoundButton() {
  $("sound-button").innerHTML = `<svg class="icon"><use href="#i-${soundEnabled ? "volume" : "muted"}"/></svg>`;
  $("sound-button").setAttribute("aria-label", soundEnabled ? "Mute sound" : "Enable sound");
  $("sound-button").title = soundEnabled ? "Sound on" : "Sound off";
}

function playMoveSound(san = "") {
  if (!soundEnabled) return;
  const capture = san.includes("x");
  const check = san.includes("+") || san.includes("#");
  playTone(capture ? 185 : check ? 480 : 310, capture ? 0.075 : 0.055);
  if (san.includes("#")) setTimeout(() => playTone(620, 0.12), 90);
}

function playTone(frequency, duration) {
  if (!soundEnabled) return;
  try {
    audioContext ||= new (window.AudioContext || window.webkitAudioContext)();
    const oscillator = audioContext.createOscillator();
    const gain = audioContext.createGain();
    oscillator.type = "sine";
    oscillator.frequency.setValueAtTime(frequency, audioContext.currentTime);
    oscillator.frequency.exponentialRampToValueAtTime(frequency * 0.82, audioContext.currentTime + duration);
    gain.gain.setValueAtTime(0.055, audioContext.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.001, audioContext.currentTime + duration);
    oscillator.connect(gain);
    gain.connect(audioContext.destination);
    oscillator.start();
    oscillator.stop(audioContext.currentTime + duration);
  } catch (_) { /* Audio is an optional enhancement. */ }
}

function showToast(message, error = false) {
  const toast = document.createElement("div");
  toast.className = `toast${error ? " error" : ""}`;
  toast.innerHTML = `<svg class="icon"><use href="#i-${error ? "close" : "check"}"/></svg><span></span>`;
  toast.querySelector("span").textContent = message;
  $("toast-region").appendChild(toast);
  setTimeout(() => {
    toast.classList.add("leaving");
    setTimeout(() => toast.remove(), 220);
  }, error ? 5000 : 3200);
}

function closeDialogs() {
  document.querySelectorAll("dialog[open]").forEach((dialog) => dialog.close());
}

function readSavedGame() {
  try {
    const saved = JSON.parse(localStorage.getItem("ferric-vercel-game") || "null");
    return saved && Array.isArray(saved.history) && ["white", "black"].includes(saved.human_color) ? saved : null;
  } catch (_) {
    return null;
  }
}

function capitalize(value) { return value.charAt(0).toUpperCase() + value.slice(1); }
function escapeHtml(value) {
  return String(value).replace(/[&<>"']/g, (character) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[character]);
}

initialize();
