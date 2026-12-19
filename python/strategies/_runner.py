"""Persistent JSON-line subprocess bridge for executing Python strategies from quant-server.exe.

Works with any local Python 3.8+ installation on Windows/Linux/macOS without requiring
version-locked PyO3 DLLs. Uses pure-ASCII JSON (`ensure_ascii=True`) on stdout so Chinese
Windows locales (GBK/cp936) never corrupt UTF-8 parsing in Rust.
"""

from __future__ import annotations

import importlib.util
import json
import sys
from pathlib import Path
from types import SimpleNamespace
from typing import Any, Dict, List


def _configure_stdio() -> None:
    for stream in (sys.stdin, sys.stdout, sys.stderr):
        try:
            if hasattr(stream, "reconfigure"):
                stream.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass


class _BridgeContext:
    def __init__(self, current_time: int, account: Dict[str, Any], positions: List[Dict[str, Any]]) -> None:
        self._current_time = current_time
        self._account = SimpleNamespace(
            total_equity=float(account.get("total_equity", 0.0)),
            cash=float(account.get("cash", 0.0)),
            available_cash=float(account.get("available_cash", 0.0)),
        )
        self._positions: Dict[tuple[str, str], Any] = {}
        for p in positions:
            key = (str(p.get("symbol", "")), str(p.get("side", "")).lower())
            self._positions[key] = SimpleNamespace(
                symbol=str(p.get("symbol", "")),
                side=str(p.get("side", "")).lower(),
                quantity=float(p.get("quantity", 0.0)),
                available_quantity=float(p.get("available_quantity", 0.0)),
                avg_cost=float(p.get("avg_cost", 0.0)),
                unrealized_pnl=float(p.get("unrealized_pnl", 0.0)),
            )
        self.orders: List[Dict[str, Any]] = []

    def current_time(self) -> int:
        return self._current_time

    def account(self) -> Any:
        return self._account

    def get_position(self, symbol: str, side: str = "buy") -> Any:
        return self._positions.get((symbol, side.lower()))

    def submit_order(self, req: Any) -> None:
        if isinstance(req, dict):
            payload = dict(req)
        else:
            payload = {
                "strategy_id": getattr(req, "strategy_id", ""),
                "symbol": getattr(req, "symbol", ""),
                "side": str(getattr(req, "side", "buy")).lower(),
                "offset": str(getattr(req, "offset", "none")).lower(),
                "order_type": str(getattr(req, "order_type", "market")).lower(),
                "price": None if getattr(req, "price", None) is None else str(getattr(req, "price")),
                "quantity": str(getattr(req, "quantity", "0")),
                "client_order_id": getattr(req, "client_order_id", None),
            }
        self.orders.append(payload)


def _load_module(py_file: Path) -> Any:
    strat_dir = str(py_file.parent.resolve())
    if strat_dir not in sys.path:
        sys.path.insert(0, strat_dir)
    spec = importlib.util.spec_from_file_location(f"user_strat_{py_file.stem}", str(py_file))
    if spec is None or spec.loader is None:
        raise RuntimeError(f"Cannot load module from {py_file}")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def _cmd_discover(dir_path: Path) -> None:
    metas = []
    if dir_path.exists():
        for py_file in sorted(dir_path.glob("*.py")):
            if py_file.name in ("base.py", "__init__.py", "_runner.py") or py_file.name.startswith("_"):
                continue
            try:
                mod = _load_module(py_file)
                meta = getattr(mod, "STRATEGY_META", {}) or {}
                metas.append(
                    {
                        "name": py_file.stem,
                        "display_name": str(meta.get("display_name", f"{py_file.stem} (Python)")),
                        "kind": "python",
                        "description": str(meta.get("description", "用户自定义 Python 策略")),
                        "default_params": meta.get("default_params", {}),
                        "source_path": str(py_file.resolve()),
                    }
                )
            except Exception as exc:
                metas.append(
                    {
                        "name": py_file.stem,
                        "display_name": f"{py_file.stem} (加载异常)",
                        "kind": "python",
                        "description": f"解析失败: {exc}",
                        "default_params": {},
                        "source_path": str(py_file.resolve()),
                    }
                )
    # ensure_ascii=True guarantees 100% valid UTF-8 on every Windows locale (GBK/cp936/cp1252).
    sys.stdout.write(json.dumps(metas, ensure_ascii=True) + "\n")
    sys.stdout.flush()


def _cmd_run(py_file: Path, strategy_id: str, params_json: str) -> None:
    mod = _load_module(py_file)
    cls = getattr(mod, "STRATEGY_CLASS", None)
    if cls is None:
        from base import BaseStrategy

        for obj in vars(mod).values():
            if isinstance(obj, type) and issubclass(obj, BaseStrategy) and obj is not BaseStrategy:
                cls = obj
                break
    if cls is None:
        raise RuntimeError(f"No STRATEGY_CLASS or BaseStrategy subclass found in {py_file.name}")

    params = json.loads(params_json) if params_json else {}
    strat = cls(strategy_id, params)

    sys.stdout.write(json.dumps({"ready": True}, ensure_ascii=True) + "\n")
    sys.stdout.flush()

    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        msg = json.loads(line)
        mtype = msg.get("type")
        if mtype == "stop":
            break
        ctx = _BridgeContext(
            current_time=int(msg.get("current_time", 0)),
            account=msg.get("account", {}),
            positions=msg.get("positions", []),
        )
        if mtype == "on_bar":
            b = msg["bar"]
            bar_obj = SimpleNamespace(
                symbol=str(b["symbol"]),
                timestamp=int(b["timestamp"]),
                open=float(b["open"]),
                high=float(b["high"]),
                low=float(b["low"]),
                close=float(b["close"]),
                volume=float(b["volume"]),
            )
            strat.on_bar(bar_obj, ctx)
        elif mtype == "on_fill":
            f = msg["fill"]
            fill_obj = SimpleNamespace(
                symbol=str(f["symbol"]),
                side=str(f["side"]),
                price=float(f["price"]),
                quantity=float(f["quantity"]),
                realized_pnl=float(f.get("realized_pnl", 0.0)),
                timestamp=int(f.get("timestamp", 0)),
            )
            if hasattr(strat, "on_fill"):
                strat.on_fill(fill_obj, ctx)

        sys.stdout.write(json.dumps({"orders": ctx.orders}, ensure_ascii=True) + "\n")
        sys.stdout.flush()


def main() -> None:
    _configure_stdio()
    if len(sys.argv) < 3:
        sys.stderr.write("usage: _runner.py --discover <dir> | --run <file> <strategy_id> <params_json>\n")
        sys.exit(2)
    mode = sys.argv[1]
    if mode == "--discover":
        _cmd_discover(Path(sys.argv[2]))
    elif mode == "--run":
        py_file = Path(sys.argv[2])
        strategy_id = sys.argv[3] if len(sys.argv) > 3 else py_file.stem
        params_json = sys.argv[4] if len(sys.argv) > 4 else "{}"
        _cmd_run(py_file, strategy_id, params_json)
    else:
        sys.stderr.write(f"unknown mode: {mode}\n")
        sys.exit(2)


if __name__ == "__main__":
    main()
