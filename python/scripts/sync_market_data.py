#!/usr/bin/env python3
"""
quant-rs 真实行情自动同步与 Parquet/CSV 导出脚本。

支持数据源：
  - akshare : A股日线（含前复权）与国内商品/股指期货
  - yfinance: 美股 / 港股 / 全球 ETF
  - tushare : Tushare Pro（需环境变量 TUSHARE_TOKEN）

用法示例：
  python3 python/scripts/sync_market_data.py --source akshare --symbol 600519.SH --name 贵州茅台 --start 20240101
  python3 python/scripts/sync_market_data.py --source yfinance --symbol AAPL --name Apple --start 2024-01-01
"""

import argparse
import csv
import datetime as dt
import json
import os
import sys
from pathlib import Path


def to_epoch_ms(date_str: str) -> int:
    s = str(date_str).strip().replace("/", "-")
    if len(s) == 8 and s.isdigit():
        s = f"{s[:4]}-{s[4:6]}-{s[6:8]}"
    d = dt.datetime.strptime(s[:10], "%Y-%m-%d").replace(tzinfo=dt.timezone.utc)
    return int(d.timestamp() * 1000)


def fetch_akshare(symbol: str, start: str, end: str):
    import akshare as ak  # type: ignore

    code = symbol.split(".")[0]
    df = ak.stock_zh_a_hist(
        symbol=code,
        period="daily",
        start_date=start.replace("-", ""),
        end_date=end.replace("-", ""),
        adjust="qfq",
    )
    rows = []
    for _, r in df.iterrows():
        rows.append(
            {
                "symbol": symbol,
                "timestamp": to_epoch_ms(str(r["日期"])),
                "open": f"{float(r['开盘']):.4f}",
                "high": f"{float(r['最高']):.4f}",
                "low": f"{float(r['最低']):.4f}",
                "close": f"{float(r['收盘']):.4f}",
                "volume": f"{float(r['成交量']):.2f}",
                "turnover": f"{float(r.get('成交额', 0)):.2f}",
                "settle_price": "",
                "open_interest": "",
                "limit_up": "",
                "limit_down": "",
            }
        )
    return rows


def fetch_yfinance(symbol: str, start: str, end: str):
    import yfinance as yf  # type: ignore

    df = yf.download(symbol, start=start, end=end, auto_adjust=True, progress=False)
    rows = []
    for idx, r in df.iterrows():
        c = float(r["Close"].iloc[0] if hasattr(r["Close"], "iloc") else r["Close"])
        o = float(r["Open"].iloc[0] if hasattr(r["Open"], "iloc") else r["Open"])
        h = float(r["High"].iloc[0] if hasattr(r["High"], "iloc") else r["High"])
        l = float(r["Low"].iloc[0] if hasattr(r["Low"], "iloc") else r["Low"])
        v = float(r["Volume"].iloc[0] if hasattr(r["Volume"], "iloc") else r["Volume"])
        rows.append(
            {
                "symbol": symbol,
                "timestamp": to_epoch_ms(idx.strftime("%Y-%m-%d")),
                "open": f"{o:.4f}",
                "high": f"{h:.4f}",
                "low": f"{l:.4f}",
                "close": f"{c:.4f}",
                "volume": f"{v:.2f}",
                "turnover": f"{c * v:.2f}",
                "settle_price": "",
                "open_interest": "",
                "limit_up": "",
                "limit_down": "",
            }
        )
    return rows


def fetch_tushare(symbol: str, start: str, end: str):
    import tushare as ts  # type: ignore

    token = os.environ.get("TUSHARE_TOKEN", "")
    if not token:
        raise RuntimeError("请先设置环境变量 TUSHARE_TOKEN")
    pro = ts.pro_api(token)
    df = pro.daily(
        ts_code=symbol,
        start_date=start.replace("-", ""),
        end_date=end.replace("-", ""),
    ).sort_values("trade_date")
    rows = []
    for _, r in df.iterrows():
        rows.append(
            {
                "symbol": symbol,
                "timestamp": to_epoch_ms(str(r["trade_date"])),
                "open": f"{float(r['open']):.4f}",
                "high": f"{float(r['high']):.4f}",
                "low": f"{float(r['low']):.4f}",
                "close": f"{float(r['close']):.4f}",
                "volume": f"{float(r['vol']) * 100:.2f}",
                "turnover": f"{float(r['amount']) * 1000:.2f}",
                "settle_price": "",
                "open_interest": "",
                "limit_up": "",
                "limit_down": "",
            }
        )
    return rows


def save_outputs(data_dir: Path, symbol: str, name: str, exchange: str, rows: list):
    data_dir.mkdir(parents=True, exist_ok=True)
    csv_path = data_dir / f"{symbol}.csv"
    fieldnames = [
        "symbol",
        "timestamp",
        "open",
        "high",
        "low",
        "close",
        "volume",
        "turnover",
        "settle_price",
        "open_interest",
        "limit_up",
        "limit_down",
    ]
    with csv_path.open("w", newline="", encoding="utf-8") as f:
        w = csv.DictWriter(f, fieldnames=fieldnames)
        w.writeheader()
        w.writerows(rows)

    # Optional Parquet archive if pandas + pyarrow are installed
    parquet_written = False
    try:
        import pandas as pd  # type: ignore

        pq_dir = data_dir / "parquet"
        pq_dir.mkdir(parents=True, exist_ok=True)
        pd.DataFrame(rows).to_parquet(pq_dir / f"{symbol}.parquet", index=False)
        parquet_written = True
    except Exception:
        pass

    # Register in data/instruments.json so quant-server picks it up automatically
    reg_path = data_dir / "instruments.json"
    existing = json.loads(reg_path.read_text(encoding="utf-8")) if reg_path.exists() else []
    existing = [item for item in existing if item.get("symbol") != symbol]
    existing.append(
        {
            "symbol": symbol,
            "name": name or symbol,
            "exchange": exchange,
            "asset_class": {"type": "stock", "t_plus_n": 1, "lot_size": "100"},
            "price_tick": "0.01",
            "price_limit_pct": "0.10",
        }
    )
    reg_path.write_text(json.dumps(existing, ensure_ascii=False, indent=2), encoding="utf-8")
    print(
        f"[OK] Synced {symbol} ({len(rows)} bars) -> {csv_path}"
        + (" + parquet archive" if parquet_written else "")
    )


def main():
    parser = argparse.ArgumentParser(description="quant-rs 真实行情自动同步工具")
    parser.add_argument("--source", choices=["akshare", "yfinance", "tushare"], required=True)
    parser.add_argument("--symbol", required=True, help="标的代码，如 600519.SH 或 AAPL")
    parser.add_argument("--name", default="", help="标的中文/英文名称")
    parser.add_argument("--exchange", default="SSE", help="交易所代码，如 SSE / SZSE / NASDAQ")
    parser.add_argument("--start", default="2024-01-01", help="起始日期 YYYY-MM-DD")
    parser.add_argument(
        "--end", default=dt.date.today().strftime("%Y-%m-%d"), help="结束日期 YYYY-MM-DD"
    )
    parser.add_argument(
        "--data-dir",
        default=str(Path(__file__).resolve().parents[2] / "data"),
        help="quant-rs 数据目录路径",
    )
    args = parser.parse_args()

    if args.source == "akshare":
        rows = fetch_akshare(args.symbol, args.start, args.end)
    elif args.source == "yfinance":
        rows = fetch_yfinance(args.symbol, args.start, args.end)
    else:
        rows = fetch_tushare(args.symbol, args.start, args.end)

    if not rows:
        print(f"[WARN] No bars returned for {args.symbol}", file=sys.stderr)
        sys.exit(1)

    save_outputs(Path(args.data_dir), args.symbol, args.name, args.exchange, rows)


if __name__ == "__main__":
    main()
