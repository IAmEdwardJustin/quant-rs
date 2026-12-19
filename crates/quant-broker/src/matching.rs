use quant_core::{
    AssetClass, Bar, Instrument, Offset, Order, OrderType, Position, Side, Tick,
};
use rust_decimal::Decimal;

use crate::config::BrokerConfig;

/// Result of attempting to match a single active order against a bar or tick.
#[derive(Debug, Clone)]
pub struct MatchOutcome {
    pub fill_price: Decimal,
    pub fill_quantity: Decimal,
    pub commission: Decimal,
    pub stamp_duty: Decimal,
    pub slippage: Decimal,
}

/// Bar-level and Tick-level conservative order matching engine.
#[derive(Debug, Clone, Default)]
pub struct MatchingEngine;

impl MatchingEngine {
    /// Attempt to match an active order against an incoming candlestick `bar`.
    ///
    /// Enforces:
    /// 1. Anti-lookahead: orders submitted on bar `T` (`order.submit_bar_ts`) cannot match until `bar.timestamp > submit_bar_ts`.
    /// 2. Limit-up / Limit-down blocking (一字涨停不成交买单、一字跌停不成交卖单).
    /// 3. Conservative gap execution (gap favorable -> fill at open; otherwise limit price).
    /// 4. Bar volume cap (`remaining_bar_liquidity`) triggering partial fills.
    pub fn match_order_on_bar(
        &self,
        order: &Order,
        bar: &Bar,
        instrument: &Instrument,
        existing_position: Option<&Position>,
        remaining_bar_liquidity: Decimal,
        config: &BrokerConfig,
    ) -> Option<MatchOutcome> {
        if !order.status.is_active() || order.symbol != bar.symbol {
            return None;
        }

        // Strict anti-lookahead guard: order submitted on bar T matches earliest on bar T+1.
        if bar.timestamp <= order.submit_bar_ts {
            return None;
        }

        // One-tick limit-up / limit-down blocking (一字涨跌停拦截).
        if Self::is_limit_up_locked(bar) && order.side == Side::Buy {
            return None;
        }
        if Self::is_limit_down_locked(bar) && order.side == Side::Sell {
            return None;
        }

        // Determine raw execution price before slippage.
        let base_price = match order.order_type {
            OrderType::Market => bar.open,
            OrderType::Limit => {
                let limit_price = order.price?;
                match order.side {
                    Side::Buy => {
                        if bar.low <= limit_price {
                            // Gap down fills at open; otherwise fills at limit price.
                            if bar.open < limit_price {
                                bar.open
                            } else {
                                limit_price
                            }
                        } else {
                            return None;
                        }
                    }
                    Side::Sell => {
                        if bar.high >= limit_price {
                            // Gap up fills at open; otherwise fills at limit price.
                            if bar.open > limit_price {
                                bar.open
                            } else {
                                limit_price
                            }
                        } else {
                            return None;
                        }
                    }
                }
            }
        };

        // Compute volume-capped fill quantity (supporting partial fills).
        let remaining_order = order.remaining_quantity();
        if remaining_order <= Decimal::ZERO || remaining_bar_liquidity <= Decimal::ZERO {
            return None;
        }

        let raw_fill_qty = remaining_order.min(remaining_bar_liquidity);
        let fill_quantity = Self::round_fill_quantity(raw_fill_qty, remaining_order, order.side, instrument);
        if fill_quantity <= Decimal::ZERO {
            return None;
        }

        // Apply adverse slippage (clamped by limit price for limit orders and bar price limits).
        let (fill_price, slippage) =
            Self::apply_slippage(base_price, order, bar, config);

        let (commission, stamp_duty) = Self::calculate_fees(
            fill_price,
            fill_quantity,
            order.side,
            order.offset,
            instrument,
            existing_position,
            config,
        );

        Some(MatchOutcome {
            fill_price,
            fill_quantity,
            commission,
            stamp_duty,
            slippage,
        })
    }

    /// Match an active order against a level-1 `tick`.
    pub fn match_order_on_tick(
        &self,
        order: &Order,
        tick: &Tick,
        instrument: &Instrument,
        existing_position: Option<&Position>,
        config: &BrokerConfig,
    ) -> Option<MatchOutcome> {
        if !order.status.is_active() || order.symbol != tick.symbol {
            return None;
        }
        if tick.timestamp <= order.submit_bar_ts {
            return None;
        }

        let (base_price, book_vol) = match order.side {
            Side::Buy => (tick.ask_price, tick.ask_volume),
            Side::Sell => (tick.bid_price, tick.bid_volume),
        };

        if base_price <= Decimal::ZERO || book_vol <= Decimal::ZERO {
            return None;
        }

        if order.order_type == OrderType::Limit {
            let limit_price = order.price?;
            match order.side {
                Side::Buy if base_price > limit_price => return None,
                Side::Sell if base_price < limit_price => return None,
                _ => {}
            }
        }

        let remaining_order = order.remaining_quantity();
        let raw_qty = remaining_order.min(book_vol);
        let fill_quantity = Self::round_fill_quantity(raw_qty, remaining_order, order.side, instrument);
        if fill_quantity <= Decimal::ZERO {
            return None;
        }

        let (commission, stamp_duty) = Self::calculate_fees(
            base_price,
            fill_quantity,
            order.side,
            order.offset,
            instrument,
            existing_position,
            config,
        );

        Some(MatchOutcome {
            fill_price: base_price,
            fill_quantity,
            commission,
            stamp_duty,
            slippage: Decimal::ZERO,
        })
    }

    /// True if the entire bar is locked at upper price limit (一字涨停).
    pub fn is_limit_up_locked(bar: &Bar) -> bool {
        bar.limit_up
            .map(|lu| bar.open >= lu && bar.low >= lu)
            .unwrap_or(false)
    }

    /// True if the entire bar is locked at lower price limit (一字跌停).
    pub fn is_limit_down_locked(bar: &Bar) -> bool {
        bar.limit_down
            .map(|ld| bar.open <= ld && bar.high <= ld)
            .unwrap_or(false)
    }

    fn round_fill_quantity(
        raw_qty: Decimal,
        remaining_order: Decimal,
        side: Side,
        instrument: &Instrument,
    ) -> Decimal {
        match instrument.asset_class {
            AssetClass::Stock { lot_size, .. } => {
                if lot_size <= Decimal::ZERO {
                    return raw_qty.trunc();
                }
                // Allow full odd-lot sell if liquidity covers the entire remaining order.
                if side == Side::Sell && raw_qty >= remaining_order {
                    return remaining_order;
                }
                let lots = (raw_qty / lot_size).trunc();
                lots * lot_size
            }
            AssetClass::Future { .. } => raw_qty.trunc(),
        }
    }

    fn apply_slippage(
        base_price: Decimal,
        order: &Order,
        bar: &Bar,
        config: &BrokerConfig,
    ) -> (Decimal, Decimal) {
        let slip_delta = base_price * config.slippage_rate();
        let mut exec_price = match order.side {
            Side::Buy => base_price + slip_delta,
            Side::Sell => (base_price - slip_delta).max(Decimal::ZERO),
        };

        // Limit order execution price must never be worse than its limit price.
        if order.order_type == OrderType::Limit {
            if let Some(limit_price) = order.price {
                exec_price = match order.side {
                    Side::Buy => exec_price.min(limit_price),
                    Side::Sell => exec_price.max(limit_price),
                };
            }
        }

        // Clamp within session price limits if defined.
        if let Some(lu) = bar.limit_up {
            exec_price = exec_price.min(lu);
        }
        if let Some(ld) = bar.limit_down {
            exec_price = exec_price.max(ld);
        }

        let actual_slippage = (exec_price - base_price).abs();
        (exec_price, actual_slippage)
    }

    pub fn calculate_fees(
        fill_price: Decimal,
        fill_quantity: Decimal,
        side: Side,
        offset: Offset,
        instrument: &Instrument,
        existing_position: Option<&Position>,
        config: &BrokerConfig,
    ) -> (Decimal, Decimal) {
        match instrument.asset_class {
            AssetClass::Stock { .. } => {
                let notional = fill_price * fill_quantity;
                let commission =
                    (notional * config.stock_commission_rate).max(config.stock_min_commission);
                let stamp_duty = if side == Side::Sell {
                    notional * config.stock_stamp_duty_rate
                } else {
                    Decimal::ZERO
                };
                (commission, stamp_duty)
            }
            AssetClass::Future { multiplier, .. } => {
                let notional = fill_price * fill_quantity * multiplier;
                let commission = match offset {
                    Offset::CloseToday => notional * config.future_close_today_rate,
                    Offset::CloseYesterday | Offset::Open | Offset::None => {
                        notional * config.future_commission_rate
                    }
                    Offset::Close => {
                        // Split across yesterday_quantity (standard rate) and today_quantity (close-today rate).
                        let yest_avail = existing_position
                            .map(|p| p.yesterday_quantity)
                            .unwrap_or(Decimal::ZERO);
                        let yest_qty = fill_quantity.min(yest_avail);
                        let today_qty = (fill_quantity - yest_qty).max(Decimal::ZERO);
                        let yest_fee =
                            fill_price * yest_qty * multiplier * config.future_commission_rate;
                        let today_fee =
                            fill_price * today_qty * multiplier * config.future_close_today_rate;
                        yest_fee + today_fee
                    }
                };
                (commission, Decimal::ZERO)
            }
        }
    }
}
