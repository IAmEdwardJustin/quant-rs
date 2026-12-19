from collections import deque
import math
from typing import Any, Dict

from base import BaseStrategy

try:
    from quant_rs import OrderRequest
except ImportError:
    # Fallback lightweight shim when imported inside embedded Rust without wheel installed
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
    "display_name": "布林带均值回归 (Python)",
    "description": "基于滚动布林带下轨买入、上轨/中轨止盈卖出的 Python 策略，底层由 Rust 引擎驱动撮合。",
    "default_params": {
        "symbol": "600519.SH",
        "window": 20,
        "num_std": 1.8,
        "order_quantity": "100",
    },
}


class BollingerReversionStrategy(BaseStrategy):
    def __init__(self, strategy_id: str, params: Dict[str, Any] | None = None) -> None:
        super().__init__(strategy_id, params)
        self.symbol: str = str(self.params.get("symbol", "600519.SH"))
        self.window: int = int(self.params.get("window", 20))
        self.num_std: float = float(self.params.get("num_std", 1.8))
        self.order_quantity: str = str(self.params.get("order_quantity", "100"))
        self.closes: deque[float] = deque(maxlen=self.window)
        self.fill_count: int = 0

    def on_bar(self, bar: Any, ctx: Any) -> None:
        if bar.symbol != self.symbol:
            return

        self.closes.append(float(bar.close))
        if len(self.closes) < self.window:
            return

        mean = sum(self.closes) / self.window
        variance = sum((x - mean) ** 2 for x in self.closes) / self.window
        std = math.sqrt(variance)
        upper = mean + self.num_std * std
        lower = mean - self.num_std * std

        pos = ctx.get_position(self.symbol, "buy")
        held_qty = pos.quantity if pos is not None else 0.0
        avail_qty = pos.available_quantity if pos is not None else 0.0

        if bar.close < lower and held_qty == 0.0:
            ctx.submit_order(
                OrderRequest(
                    strategy_id=self.id,
                    symbol=self.symbol,
                    side="buy",
                    quantity=self.order_quantity,
                    order_type="market",
                    client_order_id="py_boll_buy",
                )
            )
        elif bar.close > upper and avail_qty > 0.0:
            ctx.submit_order(
                OrderRequest(
                    strategy_id=self.id,
                    symbol=self.symbol,
                    side="sell",
                    quantity=int(avail_qty),
                    order_type="market",
                    client_order_id="py_boll_sell",
                )
            )

    def on_fill(self, fill: Any, ctx: Any) -> None:
        self.fill_count += 1


STRATEGY_CLASS = BollingerReversionStrategy
