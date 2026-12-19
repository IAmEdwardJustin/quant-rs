import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "python" / "strategies"))

import quant_rs
from bollinger_reversion import BollingerReversionStrategy


def main() -> None:
    strat = BollingerReversionStrategy(
        "py_boll_600519",
        {
            "symbol": "600519.SH",
            "window": 15,
            "num_std": 1.5,
            "order_quantity": "100",
        },
    )
    report_json = quant_rs.run_backtest(
        [strat],
        data_dir=str(ROOT / "data"),
        symbols=["600519.SH"],
        initial_capital="1000000",
        slippage_bps="2",
        latency_ms=50,
    )
    report = json.loads(report_json)
    m = report["metrics"]
    print("=== Python Strategy (PyO3 quant_rs) Backtest Summary ===")
    print(f"Initial Capital : {m['initial_capital']}")
    print(f"Final Equity    : {m['final_equity']}")
    print(f"Total Return    : {float(m['total_return']) * 100:.2f}%")
    print(f"Sharpe Ratio    : {m['sharpe_ratio']}")
    print(f"Max Drawdown    : {float(m['max_drawdown']) * 100:.2f}%")
    print(f"Total Fills     : {m['total_trades']} (on_fill callbacks: {strat.fill_count})")
    assert m["total_trades"] > 0, "Expected at least one fill from Python strategy"
    assert strat.fill_count == m["total_trades"], "on_fill callback count mismatch"


if __name__ == "__main__":
    main()
