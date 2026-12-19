from collections import deque
from typing import Any, Dict

from base import BaseStrategy

try:
    from quant_rs import OrderRequest
except ImportError:
    class OrderRequest:  # type: ignore
        def __init__(
            self,
            strategy_id: str,
            symbol: str,
            side: str,
            quantity: Any,
            order_type: str = "market",
            price: Any = None,
            offset: str = "none",
            client_order_id: str | None = None,
        ) -> None:
            self.strategy_id = strategy_id
            self.symbol = symbol
            self.side = side
            self.quantity = str(quantity)
            self.order_type = order_type
            self.price = str(price) if price is not None else None
            self.offset = offset
            self.client_order_id = client_order_id


STRATEGY_META = {
    "display_name": "RSI + 均线过滤 + ATR 移动止损 (Python)",
    "description": "价格站上长均线且 RSI 从超卖区拐头时顺势买入，持仓期间按最高价回撤 N 倍 ATR 动态移动止损离场。",
    "default_params": {
        "symbol": "600519.SH",
        "ma_window": 20,
        "rsi_window": 14,
        "rsi_buy": 42.0,
        "rsi_sell": 72.0,
        "atr_window": 14,
        "atr_stop_mult": 2.2,
        "order_quantity": "100",
    },
}


class RsiAtrTrendStrategy(BaseStrategy):
    def __init__(self, strategy_id: str, params: Dict[str, Any] | None = None) -> None:
        super().__init__(strategy_id, params)
        self.symbol: str = str(self.params.get("symbol", "600519.SH"))
        self.ma_window: int = int(self.params.get("ma_window", 20))
        self.rsi_window: int = int(self.params.get("rsi_window", 14))
        self.rsi_buy: float = float(self.params.get("rsi_buy", 42.0))
        self.rsi_sell: float = float(self.params.get("rsi_sell", 72.0))
        self.atr_window: int = int(self.params.get("atr_window", 14))
        self.atr_stop_mult: float = float(self.params.get("atr_stop_mult", 2.2))
        self.order_quantity: str = str(self.params.get("order_quantity", "100"))

        self.closes: deque[float] = deque(maxlen=max(self.ma_window, self.rsi_window + 1))
        self.trs: deque[float] = deque(maxlen=self.atr_window)
        self.prev_close: float | None = None
        self.highest_since_entry: float = 0.0

    def _calc_rsi(self) -> float | None:
        if len(self.closes) < self.rsi_window + 1:
            return None
        recent = list(self.closes)[-(self.rsi_window + 1) :]
        gains = 0.0
        losses = 0.0
        for i in range(1, len(recent)):
            diff = recent[i] - recent[i - 1]
            if diff > 0:
                gains += diff
            else:
                losses -= diff
        if losses == 0.0:
            return 100.0
        rs = (gains / self.rsi_window) / (losses / self.rsi_window)
        return 100.0 - (100.0 / (1.0 + rs))

    def on_bar(self, bar: Any, ctx: Any) -> None:
        if bar.symbol != self.symbol:
            return

        close = float(bar.close)
        high = float(bar.high)
        low = float(bar.low)

        if self.prev_close is not None:
            tr = max(high - low, abs(high - self.prev_close), abs(low - self.prev_close))
            self.trs.append(tr)
        self.prev_close = close
        self.closes.append(close)

        if len(self.closes) < self.ma_window or len(self.trs) < self.atr_window:
            return

        ma = sum(list(self.closes)[-self.ma_window :]) / self.ma_window
        atr = sum(self.trs) / len(self.trs)
        rsi = self._calc_rsi()
        if rsi is None:
            return

        pos = ctx.get_position(self.symbol, "buy")
        held_qty = pos.quantity if pos is not None else 0.0
        avail_qty = pos.available_quantity if pos is not None else 0.0

        # 无持仓：趋势向上 (收盘 > MA) 且 RSI 处于低位回调区 -> 顺势买入
        if held_qty == 0.0:
            self.highest_since_entry = 0.0
            if close > ma and rsi <= self.rsi_buy:
                ctx.submit_order(
                    OrderRequest(
                        strategy_id=self.id,
                        symbol=self.symbol,
                        side="buy",
                        quantity=self.order_quantity,
                        order_type="market",
                        client_order_id="rsi_atr_buy",
                    )
                )
        else:
            # 持仓中：更新入场后最高价，触发 ATR 移动止损或 RSI 超买止盈则卖出可用仓位 (遵循 T+1)
            self.highest_since_entry = max(self.highest_since_entry, high)
            trailing_stop = self.highest_since_entry - self.atr_stop_mult * atr
            if avail_qty > 0.0 and (close < trailing_stop or rsi >= self.rsi_sell):
                ctx.submit_order(
                    OrderRequest(
                        strategy_id=self.id,
                        symbol=self.symbol,
                        side="sell",
                        quantity=int(avail_qty),
                        order_type="market",
                        client_order_id="rsi_atr_exit",
                    )
                )


STRATEGY_CLASS = RsiAtrTrendStrategy
