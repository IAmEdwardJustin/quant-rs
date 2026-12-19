#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT_DIR"

PORT="${QUANT_SERVER_PORT:-8080}"

if [[ "${1:-}" == "--dev" ]]; then
  echo ">>> [Dev Mode] Starting quant-server on :$PORT + Vite dev server on :5173 ..."
  QUANT_SERVER_PORT="$PORT" cargo run -p quant-server &
  BACKEND_PID=$!
  trap "kill $BACKEND_PID 2>/dev/null || true" EXIT
  cd "$ROOT_DIR/web"
  [ -d node_modules ] || npm install
  npm run dev -- --host
  exit 0
fi

# Build frontend only if web/dist is missing (package already ships with prebuilt web/dist!)
if [[ ! -f "$ROOT_DIR/web/dist/index.html" ]]; then
  echo ">>> web/dist not found; building React frontend..."
  cd "$ROOT_DIR/web"
  [ -d node_modules ] || npm install
  npm run build
  cd "$ROOT_DIR"
fi

echo ">>> Starting quant-rs All-in-One Server (Rust Core + PyO3 + Web Terminal)..."
echo ">>> Open in browser: http://127.0.0.1:${PORT}"
QUANT_RS_ROOT="$ROOT_DIR" QUANT_SERVER_PORT="$PORT" cargo run --release -p quant-server
