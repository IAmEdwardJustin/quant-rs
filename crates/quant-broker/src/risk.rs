use quant_core::{
    AssetClass, Instrument, Offset, OrderRequest, OrderType, QuantError, QuantResult, Side,
};
use rust_decimal::Decimal;

use crate::config::BrokerConfig;
use crate::portfolio::Portfolio;

/// Pre-trade risk checker validating funds, margin, lot size, position caps, circuit breakers, and closable positions.
#[derive(Debug, Clone, Default)]
pub struct RiskManager;

impl RiskManager {
    /// Validate an incoming order request and return the estimated cash to freeze (if opening/buying).
    pub fn validate_order(
        &self,
        req: &OrderRequest,
        instrument: &Instrument,
        reference_price: Option<Decimal>,
        portfolio: &Portfolio,
        config: &BrokerConfig,
        circuit_breaker_tripped: bool,
    ) -> QuantResult<Decimal> {
        if req.quantity <= Decimal::ZERO {
            return Err(QuantError::InvalidOrder(
                "order quantity must be positive".to_string(),
            ));
        }

        if req.order_type == OrderType::Limit {
            match req.price {
                Some(p) if p > Decimal::ZERO => {}
                _ => {
                    return Err(QuantError::InvalidOrder(
                        "limit order must specify a positive price".to_string(),
                    ));
                }
            }
        }

        let is_opening = match instrument.asset_class {
            AssetClass::Stock { .. } => req.side == Side::Buy,
            AssetClass::Future { .. } => !req.offset.is_close(),
        };

        // Circuit breaker halts new opening orders while still allowing risk-reducing closes.
        if is_opening && circuit_breaker_tripped {
            return Err(QuantError::RiskRejected(
                "drawdown circuit breaker tripped: new opening orders halted".to_string(),
            ));
        }

        let est_price = match req.order_type {
            OrderType::Limit => req.price.unwrap(),
            OrderType::Market => reference_price.ok_or_else(|| {
                QuantError::RiskRejected(format!(
                    "no reference price available for market order on {}",
                    req.symbol
                ))
            })?,
        };

        // Optional single-order notional concentration limit.
        if is_opening {
            if let Some(max_pct) = config.max_position_pct {
                let order_notional = est_price * req.quantity * instrument.multiplier();
                let max_notional = portfolio.account().total_equity * max_pct;
                if max_notional > Decimal::ZERO && order_notional > max_notional {
                    return Err(QuantError::RiskRejected(format!(
                        "order notional {} exceeds max position cap {} ({}% of equity)",
                        order_notional.round_dp(2),
                        max_notional.round_dp(2),
                        (max_pct * Decimal::from(100)).round_dp(2)
                    )));
                }
            }
        }

        match instrument.asset_class {
            AssetClass::Stock { lot_size, .. } => {
                self.validate_stock_order(req, lot_size, est_price, portfolio, config)
            }
            AssetClass::Future {
                multiplier,
                margin_rate,
                ..
            } => self.validate_future_order(req, multiplier, margin_rate, est_price, portfolio, config),
        }
    }

    fn validate_stock_order(
        &self,
        req: &OrderRequest,
        lot_size: Decimal,
        est_price: Decimal,
        portfolio: &Portfolio,
        config: &BrokerConfig,
    ) -> QuantResult<Decimal> {
        match req.side {
            Side::Buy => {
                if lot_size > Decimal::ZERO && (req.quantity % lot_size) != Decimal::ZERO {
                    return Err(QuantError::InvalidLotSize {
                        symbol: req.symbol.clone(),
                        quantity: req.quantity,
                        lot_size,
                    });
                }

                let notional = est_price * req.quantity;
                let est_comm =
                    (notional * config.stock_commission_rate).max(config.stock_min_commission);
                let slippage_buffer = notional * config.slippage_rate();
                let required_cash = notional + est_comm + slippage_buffer;

                let available = portfolio.account().available_cash;
                if available < required_cash {
                    return Err(QuantError::InsufficientFunds {
                        required: required_cash,
                        available,
                    });
                }
                Ok(required_cash)
            }
            Side::Sell => {
                let pos = portfolio.get_position(&req.strategy_id, &req.symbol, Side::Buy);
                let available = pos.map(|p| p.available_quantity).unwrap_or(Decimal::ZERO);

                if available < req.quantity {
                    return Err(QuantError::InsufficientPosition {
                        symbol: req.symbol.clone(),
                        required: req.quantity,
                        available,
                    });
                }

                if lot_size > Decimal::ZERO
                    && (req.quantity % lot_size) != Decimal::ZERO
                    && req.quantity != available
                {
                    return Err(QuantError::InvalidLotSize {
                        symbol: req.symbol.clone(),
                        quantity: req.quantity,
                        lot_size,
                    });
                }

                Ok(Decimal::ZERO)
            }
        }
    }

    fn validate_future_order(
        &self,
        req: &OrderRequest,
        multiplier: Decimal,
        margin_rate: Decimal,
        est_price: Decimal,
        portfolio: &Portfolio,
        config: &BrokerConfig,
    ) -> QuantResult<Decimal> {
        if req.quantity.fract() != Decimal::ZERO {
            return Err(QuantError::InvalidLotSize {
                symbol: req.symbol.clone(),
                quantity: req.quantity,
                lot_size: Decimal::ONE,
            });
        }

        if !req.offset.is_close() {
            let notional = est_price * req.quantity * multiplier;
            let margin_needed = notional * margin_rate;
            let est_comm = notional * config.future_commission_rate;
            let slippage_buffer = notional * config.slippage_rate() * margin_rate;
            let required_cash = margin_needed + est_comm + slippage_buffer;

            let available = portfolio.account().available_cash;
            if available < required_cash {
                return Err(QuantError::InsufficientFunds {
                    required: required_cash,
                    available,
                });
            }
            Ok(required_cash)
        } else {
            let target_side = req.side.opposite();
            let pos = portfolio.get_position(&req.strategy_id, &req.symbol, target_side);
            let Some(pos) = pos else {
                return Err(QuantError::InsufficientPosition {
                    symbol: req.symbol.clone(),
                    required: req.quantity,
                    available: Decimal::ZERO,
                });
            };

            let available = match req.offset {
                Offset::CloseToday => pos.today_quantity.min(pos.available_quantity),
                Offset::CloseYesterday => pos.yesterday_quantity.min(pos.available_quantity),
                _ => pos.available_quantity,
            };

            if available < req.quantity {
                return Err(QuantError::InsufficientPosition {
                    symbol: req.symbol.clone(),
                    required: req.quantity,
                    available,
                });
            }

            Ok(Decimal::ZERO)
        }
    }
}
