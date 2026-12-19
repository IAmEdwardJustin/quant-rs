use std::collections::HashMap;

use quant_core::{
    Account, Bar, Broker, CorporateAction, DayClose, Fill, FillId, FuturesRollover, Instrument,
    Offset, Order, OrderId, OrderRequest, OrderStatus, OrderType, Position, PositionKey,
    QuantError, QuantResult, Side, Tick, Timestamp,
};
use rust_decimal::Decimal;

use crate::config::BrokerConfig;
use crate::matching::MatchingEngine;
use crate::portfolio::Portfolio;
use crate::risk::RiskManager;

/// Simulated broker integrating `Portfolio`, `RiskManager`, and `MatchingEngine`,
/// plus drawdown circuit breaker and futures maintenance-margin forced liquidation.
#[derive(Debug, Clone)]
pub struct SimulatedBroker {
    config: BrokerConfig,
    portfolio: Portfolio,
    risk_manager: RiskManager,
    matching_engine: MatchingEngine,
    instruments: HashMap<String, Instrument>,
    latest_prices: HashMap<String, Decimal>,
    orders: Vec<Order>,
    fills: Vec<Fill>,
    next_order_id: OrderId,
    next_fill_id: FillId,
    peak_equity: Decimal,
    circuit_breaker_tripped: bool,
}

impl SimulatedBroker {
    pub fn new(config: BrokerConfig) -> Self {
        let initial = config.initial_capital;
        let portfolio = Portfolio::new(initial);
        Self {
            config,
            portfolio,
            risk_manager: RiskManager,
            matching_engine: MatchingEngine,
            instruments: HashMap::new(),
            latest_prices: HashMap::new(),
            orders: Vec::new(),
            fills: Vec::new(),
            next_order_id: 1,
            next_fill_id: 1,
            peak_equity: initial,
            circuit_breaker_tripped: false,
        }
    }

    pub fn config(&self) -> &BrokerConfig {
        &self.config
    }

    pub fn is_circuit_breaker_tripped(&self) -> bool {
        self.circuit_breaker_tripped
    }

    fn update_drawdown_monitor(&mut self) {
        let eq = self.portfolio.account().total_equity;
        if eq > self.peak_equity {
            self.peak_equity = eq;
        }
        if let Some(halt_pct) = self.config.max_drawdown_halt_pct {
            if self.peak_equity > Decimal::ZERO {
                let dd = (self.peak_equity - eq) / self.peak_equity;
                if dd >= halt_pct {
                    self.circuit_breaker_tripped = true;
                }
            }
        }
    }

    /// Check futures maintenance margin; if `total_equity < margin_used * maintenance_margin_ratio`,
    /// force-liquidate open futures positions at latest price.
    fn check_forced_liquidation(&mut self, now: Timestamp) -> QuantResult<Vec<Fill>> {
        let acct = self.portfolio.account();
        if acct.margin_used <= Decimal::ZERO {
            return Ok(Vec::new());
        }
        let min_equity = acct.margin_used * self.config.maintenance_margin_ratio;
        if acct.total_equity >= min_equity {
            return Ok(Vec::new());
        }

        let future_positions: Vec<Position> = self
            .portfolio
            .positions()
            .into_iter()
            .filter(|p| {
                self.instruments
                    .get(&p.symbol)
                    .map(|i| i.is_future())
                    .unwrap_or(false)
            })
            .cloned()
            .collect();

        let mut liq_fills = Vec::new();
        for pos in future_positions {
            let Some(inst) = self.instruments.get(&pos.symbol).cloned() else {
                continue;
            };
            let px = self
                .latest_prices
                .get(&pos.symbol)
                .copied()
                .unwrap_or(pos.last_price);
            let close_side = pos.side.opposite();
            let order_id = self.next_order_id;
            self.next_order_id += 1;

            let order = Order {
                order_id,
                strategy_id: pos.strategy_id.clone(),
                symbol: pos.symbol.clone(),
                side: close_side,
                offset: Offset::Close,
                order_type: OrderType::Market,
                price: Some(px),
                quantity: pos.quantity,
                filled_quantity: pos.quantity,
                avg_fill_price: px,
                status: OrderStatus::Filled,
                created_at: now,
                updated_at: now,
                submit_bar_ts: now,
                reject_reason: Some("maintenance margin breach: forced liquidation".to_string()),
                client_order_id: Some("forced_liquidation".to_string()),
            };
            self.orders.push(order.clone());

            let (comm, _) = MatchingEngine::calculate_fees(
                px,
                pos.quantity,
                close_side,
                Offset::Close,
                &inst,
                Some(&pos),
                &self.config,
            );
            let fill_id = self.next_fill_id;
            self.next_fill_id += 1;
            let mut fill = Fill {
                fill_id,
                order_id,
                strategy_id: pos.strategy_id.clone(),
                symbol: pos.symbol.clone(),
                side: close_side,
                offset: Offset::Close,
                price: px,
                quantity: pos.quantity,
                commission: comm,
                stamp_duty: Decimal::ZERO,
                slippage: Decimal::ZERO,
                realized_pnl: Decimal::ZERO,
                timestamp: now,
            };
            let realized = self
                .portfolio
                .apply_fill(&fill, &order, &inst, &self.instruments)?;
            fill.realized_pnl = realized;
            self.fills.push(fill.clone());
            liq_fills.push(fill);
        }

        Ok(liq_fills)
    }

    fn record_rejected_order(&mut self, req: OrderRequest, now: Timestamp, reason: String) -> Order {
        let order_id = self.next_order_id;
        self.next_order_id += 1;

        let order = Order {
            order_id,
            strategy_id: req.strategy_id,
            symbol: req.symbol,
            side: req.side,
            offset: req.offset,
            order_type: req.order_type,
            price: req.price,
            quantity: req.quantity,
            filled_quantity: Decimal::ZERO,
            avg_fill_price: Decimal::ZERO,
            status: OrderStatus::Rejected,
            created_at: now,
            updated_at: now,
            submit_bar_ts: now,
            reject_reason: Some(reason),
            client_order_id: req.client_order_id,
        };
        self.orders.push(order.clone());
        order
    }
}

impl Broker for SimulatedBroker {
    fn register_instrument(&mut self, instrument: Instrument) {
        self.instruments.insert(instrument.symbol.clone(), instrument);
    }

    fn get_instrument(&self, symbol: &str) -> Option<&Instrument> {
        self.instruments.get(symbol)
    }

    fn submit_order(&mut self, req: OrderRequest, now: Timestamp) -> QuantResult<Order> {
        let Some(instrument) = self.instruments.get(&req.symbol).cloned() else {
            let err = QuantError::InstrumentNotFound(req.symbol.clone());
            self.record_rejected_order(req, now, err.to_string());
            return Err(err);
        };

        let ref_price = self.latest_prices.get(&req.symbol).copied();
        let cash_to_freeze = match self.risk_manager.validate_order(
            &req,
            &instrument,
            ref_price,
            &self.portfolio,
            &self.config,
            self.circuit_breaker_tripped,
        ) {
            Ok(cash) => cash,
            Err(err) => {
                self.record_rejected_order(req, now, err.to_string());
                return Err(err);
            }
        };

        let order_id = self.next_order_id;
        self.next_order_id += 1;

        if cash_to_freeze > Decimal::ZERO {
            if let Err(err) = self.portfolio.freeze_cash(order_id, cash_to_freeze) {
                self.record_rejected_order(req, now, err.to_string());
                return Err(err);
            }
        } else {
            let is_closing = match instrument.asset_class {
                quant_core::AssetClass::Stock { .. } => req.side == Side::Sell,
                quant_core::AssetClass::Future { .. } => req.offset.is_close(),
            };
            if is_closing {
                let target_side = match instrument.asset_class {
                    quant_core::AssetClass::Stock { .. } => Side::Buy,
                    quant_core::AssetClass::Future { .. } => req.side.opposite(),
                };
                let key = PositionKey::new(&req.strategy_id, &req.symbol, target_side);
                if let Err(err) = self.portfolio.freeze_position(order_id, key, req.quantity) {
                    self.record_rejected_order(req, now, err.to_string());
                    return Err(err);
                }
            }
        }

        let order = Order {
            order_id,
            strategy_id: req.strategy_id,
            symbol: req.symbol,
            side: req.side,
            offset: req.offset,
            order_type: req.order_type,
            price: req.price,
            quantity: req.quantity,
            filled_quantity: Decimal::ZERO,
            avg_fill_price: Decimal::ZERO,
            status: OrderStatus::Pending,
            created_at: now,
            updated_at: now,
            submit_bar_ts: now,
            reject_reason: None,
            client_order_id: req.client_order_id,
        };

        self.orders.push(order.clone());
        Ok(order)
    }

    fn cancel_order(&mut self, order_id: OrderId, now: Timestamp) -> QuantResult<Order> {
        let order = self
            .orders
            .iter_mut()
            .find(|o| o.order_id == order_id)
            .ok_or(QuantError::OrderNotFound(order_id))?;

        if !order.status.is_active() {
            return Err(QuantError::InvalidOrder(format!(
                "order {} is already in terminal state {:?}",
                order_id, order.status
            )));
        }

        order.status = OrderStatus::Cancelled;
        order.updated_at = now;
        let cancelled = order.clone();

        self.portfolio.release_order_freeze(order_id);
        Ok(cancelled)
    }

    fn on_bar(&mut self, bar: &Bar) -> QuantResult<Vec<Fill>> {
        self.latest_prices.insert(bar.symbol.clone(), bar.close);

        let Some(instrument) = self.instruments.get(&bar.symbol).cloned() else {
            return Ok(Vec::new());
        };

        let mut remaining_liquidity = bar.volume * self.config.max_volume_ratio;
        let mut new_fills = Vec::new();

        for idx in 0..self.orders.len() {
            if !self.orders[idx].status.is_active() || self.orders[idx].symbol != bar.symbol {
                continue;
            }

            let existing_pos = {
                let o = &self.orders[idx];
                let lookup_side = if instrument.is_stock() {
                    Side::Buy
                } else if o.offset.is_close() {
                    o.side.opposite()
                } else {
                    o.side
                };
                self.portfolio
                    .get_position(&o.strategy_id, &o.symbol, lookup_side)
                    .cloned()
            };

            let outcome = self.matching_engine.match_order_on_bar(
                &self.orders[idx],
                bar,
                &instrument,
                existing_pos.as_ref(),
                remaining_liquidity,
                &self.config,
            );

            if let Some(m) = outcome {
                remaining_liquidity = (remaining_liquidity - m.fill_quantity).max(Decimal::ZERO);

                let order = &mut self.orders[idx];
                let prev_filled = order.filled_quantity;
                let new_filled = prev_filled + m.fill_quantity;
                order.avg_fill_price = (order.avg_fill_price * prev_filled
                    + m.fill_price * m.fill_quantity)
                    / new_filled;
                order.filled_quantity = new_filled;
                order.updated_at = bar.timestamp;
                order.status = if order.filled_quantity >= order.quantity {
                    OrderStatus::Filled
                } else {
                    OrderStatus::PartiallyFilled
                };
                let order_snapshot = order.clone();

                let fill_id = self.next_fill_id;
                self.next_fill_id += 1;

                let mut fill = Fill {
                    fill_id,
                    order_id: order_snapshot.order_id,
                    strategy_id: order_snapshot.strategy_id.clone(),
                    symbol: order_snapshot.symbol.clone(),
                    side: order_snapshot.side,
                    offset: order_snapshot.offset,
                    price: m.fill_price,
                    quantity: m.fill_quantity,
                    commission: m.commission,
                    stamp_duty: m.stamp_duty,
                    slippage: m.slippage,
                    realized_pnl: Decimal::ZERO,
                    timestamp: bar.timestamp,
                };

                let realized = self.portfolio.apply_fill(
                    &fill,
                    &order_snapshot,
                    &instrument,
                    &self.instruments,
                )?;
                fill.realized_pnl = realized;

                self.fills.push(fill.clone());
                new_fills.push(fill);
            }
        }

        self.portfolio
            .mark_to_market(&bar.symbol, bar.close, &self.instruments);
        self.update_drawdown_monitor();

        let liq_fills = self.check_forced_liquidation(bar.timestamp)?;
        new_fills.extend(liq_fills);

        Ok(new_fills)
    }

    fn on_tick(&mut self, tick: &Tick) -> QuantResult<Vec<Fill>> {
        self.latest_prices.insert(tick.symbol.clone(), tick.last_price);

        let Some(instrument) = self.instruments.get(&tick.symbol).cloned() else {
            return Ok(Vec::new());
        };

        let mut new_fills = Vec::new();
        for idx in 0..self.orders.len() {
            if !self.orders[idx].status.is_active() || self.orders[idx].symbol != tick.symbol {
                continue;
            }

            let existing_pos = {
                let o = &self.orders[idx];
                let lookup_side = if instrument.is_stock() {
                    Side::Buy
                } else if o.offset.is_close() {
                    o.side.opposite()
                } else {
                    o.side
                };
                self.portfolio
                    .get_position(&o.strategy_id, &o.symbol, lookup_side)
                    .cloned()
            };

            if let Some(m) = self.matching_engine.match_order_on_tick(
                &self.orders[idx],
                tick,
                &instrument,
                existing_pos.as_ref(),
                &self.config,
            ) {
                let order = &mut self.orders[idx];
                let prev_filled = order.filled_quantity;
                let new_filled = prev_filled + m.fill_quantity;
                order.avg_fill_price = (order.avg_fill_price * prev_filled
                    + m.fill_price * m.fill_quantity)
                    / new_filled;
                order.filled_quantity = new_filled;
                order.updated_at = tick.timestamp;
                order.status = if order.filled_quantity >= order.quantity {
                    OrderStatus::Filled
                } else {
                    OrderStatus::PartiallyFilled
                };
                let order_snapshot = order.clone();

                let fill_id = self.next_fill_id;
                self.next_fill_id += 1;

                let mut fill = Fill {
                    fill_id,
                    order_id: order_snapshot.order_id,
                    strategy_id: order_snapshot.strategy_id.clone(),
                    symbol: order_snapshot.symbol.clone(),
                    side: order_snapshot.side,
                    offset: order_snapshot.offset,
                    price: m.fill_price,
                    quantity: m.fill_quantity,
                    commission: m.commission,
                    stamp_duty: m.stamp_duty,
                    slippage: m.slippage,
                    realized_pnl: Decimal::ZERO,
                    timestamp: tick.timestamp,
                };

                let realized = self.portfolio.apply_fill(
                    &fill,
                    &order_snapshot,
                    &instrument,
                    &self.instruments,
                )?;
                fill.realized_pnl = realized;

                self.fills.push(fill.clone());
                new_fills.push(fill);
            }
        }

        self.portfolio
            .mark_to_market(&tick.symbol, tick.last_price, &self.instruments);
        self.update_drawdown_monitor();
        Ok(new_fills)
    }

    fn on_corporate_action(&mut self, action: &CorporateAction) -> QuantResult<()> {
        self.portfolio
            .apply_corporate_action(action, &self.instruments);
        Ok(())
    }

    fn on_futures_rollover(&mut self, rollover: &FuturesRollover) -> QuantResult<Vec<Fill>> {
        let old_inst = self
            .instruments
            .get(&rollover.old_symbol)
            .cloned()
            .ok_or_else(|| QuantError::InstrumentNotFound(rollover.old_symbol.clone()))?;
        let new_inst = self
            .instruments
            .get(&rollover.new_symbol)
            .cloned()
            .ok_or_else(|| QuantError::InstrumentNotFound(rollover.new_symbol.clone()))?;

        let positions_to_roll: Vec<Position> = self
            .portfolio
            .positions()
            .into_iter()
            .filter(|p| p.symbol == rollover.old_symbol && p.quantity > Decimal::ZERO)
            .cloned()
            .collect();

        let mut rollover_fills = Vec::new();

        for pos in positions_to_roll {
            let close_side = pos.side.opposite();
            let close_order_id = self.next_order_id;
            self.next_order_id += 1;
            let close_order = Order {
                order_id: close_order_id,
                strategy_id: pos.strategy_id.clone(),
                symbol: rollover.old_symbol.clone(),
                side: close_side,
                offset: Offset::Close,
                order_type: OrderType::Market,
                price: Some(rollover.old_close_price),
                quantity: pos.quantity,
                filled_quantity: pos.quantity,
                avg_fill_price: rollover.old_close_price,
                status: OrderStatus::Filled,
                created_at: rollover.timestamp,
                updated_at: rollover.timestamp,
                submit_bar_ts: rollover.timestamp,
                reject_reason: None,
                client_order_id: Some("rollover_close".to_string()),
            };
            self.orders.push(close_order.clone());

            let (close_comm, _) = MatchingEngine::calculate_fees(
                rollover.old_close_price,
                pos.quantity,
                close_side,
                Offset::Close,
                &old_inst,
                Some(&pos),
                &self.config,
            );
            let close_fill_id = self.next_fill_id;
            self.next_fill_id += 1;
            let mut close_fill = Fill {
                fill_id: close_fill_id,
                order_id: close_order_id,
                strategy_id: pos.strategy_id.clone(),
                symbol: rollover.old_symbol.clone(),
                side: close_side,
                offset: Offset::Close,
                price: rollover.old_close_price,
                quantity: pos.quantity,
                commission: close_comm,
                stamp_duty: Decimal::ZERO,
                slippage: Decimal::ZERO,
                realized_pnl: Decimal::ZERO,
                timestamp: rollover.timestamp,
            };
            let realized = self.portfolio.apply_fill(
                &close_fill,
                &close_order,
                &old_inst,
                &self.instruments,
            )?;
            close_fill.realized_pnl = realized;
            self.fills.push(close_fill.clone());
            rollover_fills.push(close_fill);

            let open_order_id = self.next_order_id;
            self.next_order_id += 1;
            let open_order = Order {
                order_id: open_order_id,
                strategy_id: pos.strategy_id.clone(),
                symbol: rollover.new_symbol.clone(),
                side: pos.side,
                offset: Offset::Open,
                order_type: OrderType::Market,
                price: Some(rollover.new_open_price),
                quantity: pos.quantity,
                filled_quantity: pos.quantity,
                avg_fill_price: rollover.new_open_price,
                status: OrderStatus::Filled,
                created_at: rollover.timestamp,
                updated_at: rollover.timestamp,
                submit_bar_ts: rollover.timestamp,
                reject_reason: None,
                client_order_id: Some("rollover_open".to_string()),
            };
            self.orders.push(open_order.clone());

            let (open_comm, _) = MatchingEngine::calculate_fees(
                rollover.new_open_price,
                pos.quantity,
                pos.side,
                Offset::Open,
                &new_inst,
                None,
                &self.config,
            );
            let open_fill_id = self.next_fill_id;
            self.next_fill_id += 1;
            let open_fill = Fill {
                fill_id: open_fill_id,
                order_id: open_order_id,
                strategy_id: pos.strategy_id.clone(),
                symbol: rollover.new_symbol.clone(),
                side: pos.side,
                offset: Offset::Open,
                price: rollover.new_open_price,
                quantity: pos.quantity,
                commission: open_comm,
                stamp_duty: Decimal::ZERO,
                slippage: Decimal::ZERO,
                realized_pnl: Decimal::ZERO,
                timestamp: rollover.timestamp,
            };
            self.portfolio
                .apply_fill(&open_fill, &open_order, &new_inst, &self.instruments)?;
            self.fills.push(open_fill.clone());
            rollover_fills.push(open_fill);
        }

        self.latest_prices
            .insert(rollover.new_symbol.clone(), rollover.new_open_price);
        Ok(rollover_fills)
    }

    fn on_day_close(&mut self, day_close: &DayClose) -> QuantResult<()> {
        self.portfolio.on_day_close(day_close, &self.instruments);
        self.update_drawdown_monitor();
        let _ = self.check_forced_liquidation(day_close.timestamp)?;
        Ok(())
    }

    fn account(&self) -> &Account {
        self.portfolio.account()
    }

    fn positions(&self) -> Vec<&Position> {
        self.portfolio.positions()
    }

    fn get_position(&self, strategy_id: &str, symbol: &str, side: Side) -> Option<&Position> {
        self.portfolio.get_position(strategy_id, symbol, side)
    }

    fn orders(&self) -> &[Order] {
        &self.orders
    }

    fn fills(&self) -> &[Fill] {
        &self.fills
    }
}
