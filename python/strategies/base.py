from abc import ABC, abstractmethod
from typing import Any, Dict


class BaseStrategy(ABC):
    """Base class for user-defined Python strategies executed by the Rust quant-rs engine."""

    def __init__(self, strategy_id: str, params: Dict[str, Any] | None = None) -> None:
        self.id = strategy_id
        self.params = params or {}

    @abstractmethod
    def on_bar(self, bar: Any, ctx: Any) -> None:
        """Called by the Rust engine on every incoming bar (no lookahead)."""
        raise NotImplementedError

    def on_fill(self, fill: Any, ctx: Any) -> None:
        """Optional callback invoked whenever an order submitted by this strategy fills."""
        return None
