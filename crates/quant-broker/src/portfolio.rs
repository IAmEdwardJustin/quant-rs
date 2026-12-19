use std::collections::{BTreeMap, HashMap};

use quant_core::{
    Account, AssetClass, CorporateAction, DayClose, Fill, Instrument, Offset, Order, OrderId,
    Position, PositionKey, QuantError, QuantResult, Side,
};
use rust_decimal::Decimal;

/// Dual-track ledger isolating positions by `(strategy_id, symbol, side)`.
/// Supports Stock T+1 settlement & corporate actions alongside Futures long/short margin & daily MTM.
#[derive(Debug, Clone)]
pub struct Portfolio {
    account: Account,
    positions: BTreeMap<PositionKey, Position>,
    /// Cash temporarily frozen by active pending buy/open orders.
    frozen_cash_by_order: HashMap<OrderId, Decimal>,
    /// Position quantity temporarily frozen by active pending sell/close orders.
    frozen_pos_by_order: HashMap<OrderId, (PositionKey, Decimal)>,
}

impl Portfolio {
    pub fn new(initial_capital: Decimal) -> Self {
        Self {
            account: Account::new(initial_capital),
            positions: BTreeMap::new(),
            frozen_cash_by_order: HashMap::new(),
            frozen_pos_by_order: HashMap::new(),
        }
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    pub fn positions(&self) -> Vec<&Position> {
        self.positions
            .values()
            .filter(|p| p.quantity > Decimal::ZERO)
            .collect()
    }

    pub fn get_position(&self, strategy_id: &str, symbol: &str, side: Side) -> Option<&Position> {
        let key = PositionKey::new(strategy_id, symbol, side);
        self.positions.get(&key).filter(|p| p.quantity > Decimal::ZERO)
    }

    /// Reserve cash for an active buy/open order.
    pub fn freeze_cash(&mut self, order_id: OrderId, amount: Decimal) -> QuantResult<()> {
        if amount <= Decimal::ZERO {
            return Ok(());
        }
        if self.account.available_cash < amount {
            return Err(QuantError::InsufficientFunds {
                required: amount,
                available: self.account.available_cash,
            });
        }
        self.account.available_cash -= amount;
        self.account.frozen_cash += amount;
        self.frozen_cash_by_order.insert(order_id, amount);
        Ok(())
    }

    /// Reserve available position quantity for an active sell/close order.
    pub fn freeze_position(
        &mut self,
        order_id: OrderId,
        key: PositionKey,
        quantity: Decimal,
    ) -> QuantResult<()> {
        let pos = self
            .positions
            .get_mut(&key)
            .ok_or_else(|| QuantError::InsufficientPosition {
                symbol: key.symbol.clone(),
                required: quantity,
                available: Decimal::ZERO,
            })?;

        if pos.available_quantity < quantity {
            return Err(QuantError::InsufficientPosition {
                symbol: key.symbol.clone(),
                required: quantity,
                available: pos.available_quantity,
            });
        }

        pos.available_quantity -= quantity;
        pos.frozen_quantity += quantity;
        self.frozen_pos_by_order.insert(order_id, (key, quantity));
        Ok(())
    }

    /// Release any remaining frozen cash or position when an order is cancelled.
    pub fn release_order_freeze(&mut self, order_id: OrderId) {
        if let Some(amount) = self.frozen_cash_by_order.remove(&order_id) {
            self.account.frozen_cash = (self.account.frozen_cash - amount).max(Decimal::ZERO);
            self.account.available_cash += amount;
        }
        if let Some((key, qty)) = self.frozen_pos_by_order.remove(&order_id) {
            if let Some(pos) = self.positions.get_mut(&key) {
                let release = qty.min(pos.frozen_quantity);
                pos.frozen_quantity -= release;
                pos.available_quantity += release;
            }
        }
    }

    /// Release a proportional share of frozen cash for an order (or all if order is fully filled).
    fn release_frozen_cash_for_fill(&mut self, order: &Order, fill_qty: Decimal) {
        if let Some(frozen) = self.frozen_cash_by_order.get_mut(&order.order_id) {
            let release = if order.remaining_quantity() == Decimal::ZERO {
                let all = *frozen;
                *frozen = Decimal::ZERO;
                all
            } else {
                let prev_remaining = order.remaining_quantity() + fill_qty;
                if prev_remaining > Decimal::ZERO {
                    let ratio = fill_qty / prev_remaining;
                    let part = (*frozen * ratio).min(*frozen);
                    *frozen -= part;
                    part
                } else {
                    Decimal::ZERO
                }
            };
            self.account.frozen_cash = (self.account.frozen_cash - release).max(Decimal::ZERO);
            self.account.available_cash += release;
            if *frozen == Decimal::ZERO {
                self.frozen_cash_by_order.remove(&order.order_id);
            }
        }
    }

    /// Consume frozen position reservation on a close/sell fill.
    fn consume_frozen_pos_for_fill(&mut self, order_id: OrderId, fill_qty: Decimal) {
        if let Some((_, frozen_qty)) = self.frozen_pos_by_order.get_mut(&order_id) {
            *frozen_qty = (*frozen_qty - fill_qty).max(Decimal::ZERO);
            if *frozen_qty == Decimal::ZERO {
                self.frozen_pos_by_order.remove(&order_id);
            }
        }
    }

    /// Apply a fill to the dual-track ledger and return the computed realized PnL for this fill.
    pub fn apply_fill(
        &mut self,
        fill: &Fill,
        order: &Order,
        instrument: &Instrument,
        instruments: &HashMap<String, Instrument>,
    ) -> QuantResult<Decimal> {
        self.account.total_commission += fill.commission;
        self.account.total_stamp_duty += fill.stamp_duty;

        let realized_pnl = match instrument.asset_class {
            AssetClass::Stock { t_plus_n, .. } => {
                self.apply_stock_fill(fill, order, t_plus_n)?
            }
            AssetClass::Future {
                multiplier,
                margin_rate,
                ..
            } => self.apply_future_fill(fill, order, multiplier, margin_rate)?,
        };

        self.recalculate_equity(instruments);
        Ok(realized_pnl)
    }

    fn apply_stock_fill(
        &mut self,
        fill: &Fill,
        order: &Order,
        t_plus_n: u8,
    ) -> QuantResult<Decimal> {
        let key = PositionKey::new(&fill.strategy_id, &fill.symbol, Side::Buy);
        let fees = fill.commission + fill.stamp_duty;

        match fill.side {
            Side::Buy => {
                self.release_frozen_cash_for_fill(order, fill.quantity);

                let total_cost = fill.price * fill.quantity + fees;
                self.account.cash -= total_cost;
                self.account.available_cash -= total_cost;

                let pos = self
                    .positions
                    .entry(key)
                    .or_insert_with(|| Position::empty(&fill.strategy_id, &fill.symbol, Side::Buy));

                let new_qty = pos.quantity + fill.quantity;
                if new_qty > Decimal::ZERO {
                    pos.avg_cost =
                        (pos.avg_cost * pos.quantity + fill.price * fill.quantity) / new_qty;
                }
                pos.quantity = new_qty;
                pos.today_quantity += fill.quantity;
                pos.last_price = fill.price;

                if t_plus_n == 0 {
                    pos.available_quantity += fill.quantity;
                } else {
                    // T+1: newly bought shares are frozen until DayClose.
                    pos.frozen_quantity += fill.quantity;
                }

                Ok(Decimal::ZERO)
            }
            Side::Sell => {
                self.consume_frozen_pos_for_fill(order.order_id, fill.quantity);

                let pos = self.positions.get_mut(&key).ok_or_else(|| {
                    QuantError::InsufficientPosition {
                        symbol: fill.symbol.clone(),
                        required: fill.quantity,
                        available: Decimal::ZERO,
                    }
                })?;

                let realized = (fill.price - pos.avg_cost) * fill.quantity - fees;
                let proceeds = fill.price * fill.quantity - fees;

                self.account.cash += proceeds;
                self.account.available_cash += proceeds;
                self.account.realized_pnl += realized;

                pos.frozen_quantity = (pos.frozen_quantity - fill.quantity).max(Decimal::ZERO);
                pos.quantity = (pos.quantity - fill.quantity).max(Decimal::ZERO);
                pos.realized_pnl += realized;
                pos.last_price = fill.price;

                // Deduct yesterday shares first, then today shares (for T+0 stocks).
                let from_yest = pos.yesterday_quantity.min(fill.quantity);
                pos.yesterday_quantity -= from_yest;
                let rem = fill.quantity - from_yest;
                if rem > Decimal::ZERO {
                    pos.today_quantity = (pos.today_quantity - rem).max(Decimal::ZERO);
                }

                if pos.quantity == Decimal::ZERO {
                    pos.avg_cost = Decimal::ZERO;
                    pos.available_quantity = Decimal::ZERO;
                    pos.frozen_quantity = Decimal::ZERO;
                    pos.unrealized_pnl = Decimal::ZERO;
                    pos.market_value = Decimal::ZERO;
                }

                Ok(realized)
            }
        }
    }

    fn apply_future_fill(
        &mut self,
        fill: &Fill,
        order: &Order,
        multiplier: Decimal,
        margin_rate: Decimal,
    ) -> QuantResult<Decimal> {
        let fees = fill.commission + fill.stamp_duty;

        if !fill.offset.is_close() {
            // Opening a Long (Buy) or Short (Sell) futures position.
            self.release_frozen_cash_for_fill(order, fill.quantity);

            let margin_needed = fill.price * fill.quantity * multiplier * margin_rate;
            self.account.cash -= margin_needed + fees;
            self.account.available_cash -= margin_needed + fees;
            self.account.margin_used += margin_needed;

            let key = PositionKey::new(&fill.strategy_id, &fill.symbol, fill.side);
            let pos = self
                .positions
                .entry(key)
                .or_insert_with(|| Position::empty(&fill.strategy_id, &fill.symbol, fill.side));

            let new_qty = pos.quantity + fill.quantity;
            if new_qty > Decimal::ZERO {
                pos.avg_cost =
                    (pos.avg_cost * pos.quantity + fill.price * fill.quantity) / new_qty;
            }
            pos.quantity = new_qty;
            pos.today_quantity += fill.quantity;
            // Futures are T+0: newly opened contracts are immediately closable.
            pos.available_quantity += fill.quantity;
            pos.margin_used += margin_needed;
            pos.last_price = fill.price;

            Ok(Decimal::ZERO)
        } else {
            // Closing opposite futures position: Sell closes Long, Buy closes Short.
            self.consume_frozen_pos_for_fill(order.order_id, fill.quantity);

            let target_side = fill.side.opposite();
            let key = PositionKey::new(&fill.strategy_id, &fill.symbol, target_side);
            let pos = self.positions.get_mut(&key).ok_or_else(|| {
                QuantError::InsufficientPosition {
                    symbol: fill.symbol.clone(),
                    required: fill.quantity,
                    available: Decimal::ZERO,
                }
            })?;

            let old_qty = pos.quantity;
            let dir_sign = match target_side {
                Side::Buy => Decimal::ONE,
                Side::Sell => -Decimal::ONE,
            };

            let gross_pnl = (fill.price - pos.avg_cost) * fill.quantity * multiplier * dir_sign;
            let realized = gross_pnl - fees;

            let released_margin = if old_qty <= fill.quantity || old_qty == Decimal::ZERO {
                pos.margin_used
            } else {
                pos.margin_used * (fill.quantity / old_qty)
            };

            pos.margin_used = (pos.margin_used - released_margin).max(Decimal::ZERO);
            self.account.margin_used = (self.account.margin_used - released_margin).max(Decimal::ZERO);

            self.account.cash += released_margin + realized;
            self.account.available_cash += released_margin + realized;
            self.account.realized_pnl += realized;

            pos.frozen_quantity = (pos.frozen_quantity - fill.quantity).max(Decimal::ZERO);
            pos.quantity = (pos.quantity - fill.quantity).max(Decimal::ZERO);
            pos.realized_pnl += realized;
            pos.last_price = fill.price;

            match fill.offset {
                Offset::CloseToday => {
                    pos.today_quantity = (pos.today_quantity - fill.quantity).max(Decimal::ZERO);
                }
                Offset::CloseYesterday => {
                    pos.yesterday_quantity =
                        (pos.yesterday_quantity - fill.quantity).max(Decimal::ZERO);
                }
                _ => {
                    let from_yest = pos.yesterday_quantity.min(fill.quantity);
                    pos.yesterday_quantity -= from_yest;
                    let rem = fill.quantity - from_yest;
                    if rem > Decimal::ZERO {
                        pos.today_quantity = (pos.today_quantity - rem).max(Decimal::ZERO);
                    }
                }
            }

            if pos.quantity == Decimal::ZERO {
                pos.avg_cost = Decimal::ZERO;
                pos.margin_used = Decimal::ZERO;
                pos.available_quantity = Decimal::ZERO;
                pos.frozen_quantity = Decimal::ZERO;
                pos.unrealized_pnl = Decimal::ZERO;
                pos.market_value = Decimal::ZERO;
            }

            Ok(realized)
        }
    }

    /// Update mark-to-market price for all positions holding `symbol`.
    pub fn mark_to_market(
        &mut self,
        symbol: &str,
        price: Decimal,
        instruments: &HashMap<String, Instrument>,
    ) {
        for pos in self.positions.values_mut() {
            if pos.symbol == symbol && pos.quantity > Decimal::ZERO {
                pos.last_price = price;
            }
        }
        self.recalculate_equity(instruments);
    }

    /// Apply stock corporate action (cash dividend, bonus shares, stock split).
    pub fn apply_corporate_action(
        &mut self,
        action: &CorporateAction,
        instruments: &HashMap<String, Instrument>,
    ) {
        let share_factor = action.split_ratio + action.stock_dividend_ratio;

        for pos in self.positions.values_mut() {
            if pos.symbol != action.symbol || pos.quantity <= Decimal::ZERO {
                continue;
            }
            if let Some(inst) = instruments.get(&pos.symbol) {
                if !inst.is_stock() {
                    continue;
                }
            }

            if action.cash_dividend_per_share > Decimal::ZERO {
                let div_cash = pos.quantity * action.cash_dividend_per_share;
                self.account.cash += div_cash;
                self.account.available_cash += div_cash;
                self.account.realized_pnl += div_cash;
                pos.realized_pnl += div_cash;
            }

            if share_factor > Decimal::ZERO && share_factor != Decimal::ONE {
                pos.quantity = (pos.quantity * share_factor).trunc();
                pos.available_quantity = (pos.available_quantity * share_factor).trunc();
                pos.frozen_quantity = (pos.quantity - pos.available_quantity).max(Decimal::ZERO);
                pos.yesterday_quantity = (pos.yesterday_quantity * share_factor).trunc();
                pos.today_quantity = (pos.quantity - pos.yesterday_quantity).max(Decimal::ZERO);
                pos.avg_cost /= share_factor;
                pos.last_price /= share_factor;
            }
        }

        self.recalculate_equity(instruments);
    }

    /// End-of-day settlement:
    /// 1. Stock: unfreeze T+1 positions (preserving any pending-order freezes).
    /// 2. Future: daily mark-to-market settlement by `settle_price`, adjusting margin & cash.
    pub fn on_day_close(
        &mut self,
        day_close: &DayClose,
        instruments: &HashMap<String, Instrument>,
    ) {
        // Compute active order position freezes per PositionKey.
        let mut order_frozen_map: HashMap<PositionKey, Decimal> = HashMap::new();
        for (key, qty) in self.frozen_pos_by_order.values() {
            *order_frozen_map.entry(key.clone()).or_insert(Decimal::ZERO) += *qty;
        }

        for (key, pos) in self.positions.iter_mut() {
            if pos.quantity <= Decimal::ZERO {
                continue;
            }

            let Some(inst) = instruments.get(&pos.symbol) else {
                continue;
            };

            match inst.asset_class {
                AssetClass::Stock { .. } => {
                    // Roll today -> yesterday and release T+1 freeze.
                    pos.yesterday_quantity += pos.today_quantity;
                    pos.today_quantity = Decimal::ZERO;
                    let order_frozen = order_frozen_map
                        .get(key)
                        .copied()
                        .unwrap_or(Decimal::ZERO);
                    pos.frozen_quantity = order_frozen;
                    pos.available_quantity = (pos.quantity - order_frozen).max(Decimal::ZERO);
                }
                AssetClass::Future {
                    multiplier,
                    margin_rate,
                    ..
                } => {
                    let settle_price = day_close
                        .settle_prices
                        .get(&pos.symbol)
                        .copied()
                        .unwrap_or(pos.last_price);

                    let dir_sign = match pos.side {
                        Side::Buy => Decimal::ONE,
                        Side::Sell => -Decimal::ONE,
                    };

                    let mtm_pnl =
                        (settle_price - pos.avg_cost) * pos.quantity * multiplier * dir_sign;
                    let new_margin = settle_price * pos.quantity * multiplier * margin_rate;
                    let margin_delta = new_margin - pos.margin_used;

                    self.account.cash += mtm_pnl - margin_delta;
                    self.account.available_cash += mtm_pnl - margin_delta;
                    self.account.margin_used += margin_delta;
                    self.account.realized_pnl += mtm_pnl;

                    pos.margin_used = new_margin;
                    pos.realized_pnl += mtm_pnl;
                    pos.avg_cost = settle_price;
                    pos.last_price = settle_price;
                    pos.unrealized_pnl = Decimal::ZERO;

                    pos.yesterday_quantity += pos.today_quantity;
                    pos.today_quantity = Decimal::ZERO;
                }
            }
        }

        self.recalculate_equity(instruments);
    }

    /// Recompute position market values, unrealized PnL, and account total equity.
    pub fn recalculate_equity(&mut self, instruments: &HashMap<String, Instrument>) {
        let mut stock_mv = Decimal::ZERO;
        let mut future_upnl = Decimal::ZERO;
        let mut total_upnl = Decimal::ZERO;

        for pos in self.positions.values_mut() {
            if pos.quantity <= Decimal::ZERO {
                pos.market_value = Decimal::ZERO;
                pos.unrealized_pnl = Decimal::ZERO;
                continue;
            }
            let Some(inst) = instruments.get(&pos.symbol) else {
                continue;
            };

            match inst.asset_class {
                AssetClass::Stock { .. } => {
                    pos.market_value = pos.quantity * pos.last_price;
                    pos.unrealized_pnl = (pos.last_price - pos.avg_cost) * pos.quantity;
                    stock_mv += pos.market_value;
                    total_upnl += pos.unrealized_pnl;
                }
                AssetClass::Future { multiplier, .. } => {
                    let dir_sign = match pos.side {
                        Side::Buy => Decimal::ONE,
                        Side::Sell => -Decimal::ONE,
                    };
                    pos.market_value = pos.quantity * pos.last_price * multiplier;
                    pos.unrealized_pnl =
                        (pos.last_price - pos.avg_cost) * pos.quantity * multiplier * dir_sign;
                    future_upnl += pos.unrealized_pnl;
                    total_upnl += pos.unrealized_pnl;
                }
            }
        }

        self.account.unrealized_pnl = total_upnl;
        self.account.total_equity =
            self.account.cash + self.account.margin_used + stock_mv + future_upnl;
    }
}
