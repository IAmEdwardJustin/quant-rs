pub mod broker;
pub mod config;
pub mod execution;
pub mod matching;
pub mod portfolio;
pub mod risk;

pub use broker::SimulatedBroker;
pub use config::BrokerConfig;
pub use execution::{AlgoExecutionPlan, AlgoSlice, ExecutionAlgoEngine, ExecutionAlgoType, L1Quote};
pub use matching::MatchingEngine;
pub use portfolio::Portfolio;
pub use risk::RiskManager;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use quant_core::{
        AssetClass, Bar, Broker, CorporateAction, DayClose, Instrument, Offset, OrderRequest,
        OrderStatus, OrderType, QuantError, Side,
    };
    use rust_decimal::Decimal;
    use rust_decimal_macros::dec;

    use super::*;

    fn stock_instrument() -> Instrument {
        Instrument {
            symbol: "600519.SH".to_string(),
            name: "Kweichow Moutai".to_string(),
            exchange: "SSE".to_string(),
            asset_class: AssetClass::Stock {
                t_plus_n: 1,
                lot_size: dec!(100),
            },
            price_tick: dec!(0.01),
            price_limit_pct: Some(dec!(0.10)),
        }
    }

    fn future_instrument() -> Instrument {
        Instrument {
            symbol: "IF2506.CFFEX".to_string(),
            name: "CSI 300 Index Future".to_string(),
            exchange: "CFFEX".to_string(),
            asset_class: AssetClass::Future {
                multiplier: dec!(300),
                margin_rate: dec!(0.12),
                expire_ts: 1750406400000,
            },
            price_tick: dec!(0.2),
            price_limit_pct: Some(dec!(0.10)),
        }
    }

    fn make_bar(
        symbol: &str,
        ts: i64,
        open: Decimal,
        high: Decimal,
        low: Decimal,
        close: Decimal,
        volume: Decimal,
        limit_up: Option<Decimal>,
        limit_down: Option<Decimal>,
    ) -> Bar {
        Bar {
            symbol: symbol.to_string(),
            timestamp: ts,
            open,
            high,
            low,
            close,
            volume,
            turnover: close * volume,
            settle_price: None,
            open_interest: None,
            limit_up,
            limit_down,
        }
    }

    #[test]
    fn stock_t_plus_1_freeze_and_day_close_unfreeze() {
        let mut cfg = BrokerConfig::default();
        cfg.slippage_bps = dec!(0);
        let mut broker = SimulatedBroker::new(cfg);
        broker.register_instrument(stock_instrument());

        // Bar T=1000: submit limit buy for 200 shares @ 100.00
        let bar1 = make_bar("600519.SH", 1000, dec!(100), dec!(101), dec!(99), dec!(100), dec!(10000), None, None);
        broker.on_bar(&bar1).unwrap();

        let buy_req = OrderRequest {
            strategy_id: "strat_a".to_string(),
            symbol: "600519.SH".to_string(),
            side: Side::Buy,
            offset: Offset::None,
            order_type: OrderType::Limit,
            price: Some(dec!(100)),
            quantity: dec!(200),
            client_order_id: None,
        };
        let order = broker.submit_order(buy_req, 1000).unwrap();
        assert_eq!(order.status, OrderStatus::Pending);

        // Same timestamp bar must NOT match (anti-lookahead).
        let same_ts_fills = broker.on_bar(&bar1).unwrap();
        assert!(same_ts_fills.is_empty());

        // Bar T=2000: fills at limit price 100.00
        let bar2 = make_bar("600519.SH", 2000, dec!(100.5), dec!(102), dec!(99.5), dec!(101), dec!(10000), None, None);
        let fills = broker.on_bar(&bar2).unwrap();
        assert_eq!(fills.len(), 1);
        assert_eq!(fills[0].price, dec!(100));
        assert_eq!(fills[0].quantity, dec!(200));

        // Check T+1: 200 shares held, 0 available, 200 frozen.
        let pos = broker.get_position("strat_a", "600519.SH", Side::Buy).unwrap();
        assert_eq!(pos.quantity, dec!(200));
        assert_eq!(pos.available_quantity, dec!(0));
        assert_eq!(pos.frozen_quantity, dec!(200));

        // Attempt to sell on the same day must be rejected by RiskManager.
        let sell_req = OrderRequest {
            strategy_id: "strat_a".to_string(),
            symbol: "600519.SH".to_string(),
            side: Side::Sell,
            offset: Offset::None,
            order_type: OrderType::Limit,
            price: Some(dec!(101)),
            quantity: dec!(100),
            client_order_id: None,
        };
        let err = broker.submit_order(sell_req.clone(), 2000).unwrap_err();
        assert!(matches!(err, QuantError::InsufficientPosition { .. }));

        // Rejected order is recorded in audit log with reason.
        assert_eq!(broker.orders().last().unwrap().status, OrderStatus::Rejected);
        assert!(broker.orders().last().unwrap().reject_reason.is_some());

        // DayClose unfreezes T+1 shares.
        broker
            .on_day_close(&DayClose {
                trading_date: "2025-01-02".to_string(),
                timestamp: 2500,
                settle_prices: BTreeMap::new(),
            })
            .unwrap();

        let pos_after = broker.get_position("strat_a", "600519.SH", Side::Buy).unwrap();
        assert_eq!(pos_after.available_quantity, dec!(200));
        assert_eq!(pos_after.frozen_quantity, dec!(0));
        assert_eq!(pos_after.yesterday_quantity, dec!(200));
        assert_eq!(pos_after.today_quantity, dec!(0));

        // Next day sell succeeds and incurs stamp duty + commission.
        let sell_order = broker.submit_order(sell_req, 3000).unwrap();
        assert_eq!(sell_order.status, OrderStatus::Pending);

        let bar3 = make_bar("600519.SH", 4000, dec!(105), dec!(106), dec!(104), dec!(105), dec!(10000), None, None);
        let sell_fills = broker.on_bar(&bar3).unwrap();
        assert_eq!(sell_fills.len(), 1);
        // Gap up above limit 101 -> fills conservatively at bar open 105!
        assert_eq!(sell_fills[0].price, dec!(105));
        assert!(sell_fills[0].stamp_duty > dec!(0));
        assert!(sell_fills[0].realized_pnl > dec!(0));
    }

    #[test]
    fn limit_up_and_limit_down_locked_bars_block_execution() {
        let mut cfg = BrokerConfig::default();
        cfg.slippage_bps = dec!(0);
        let mut broker = SimulatedBroker::new(cfg);
        broker.register_instrument(stock_instrument());

        let bar0 = make_bar("600519.SH", 1000, dec!(100), dec!(100), dec!(100), dec!(100), dec!(10000), Some(dec!(110)), Some(dec!(90)));
        broker.on_bar(&bar0).unwrap();

        // Place buy order @ 110.
        broker
            .submit_order(
                OrderRequest {
                    strategy_id: "s1".to_string(),
                    symbol: "600519.SH".to_string(),
                    side: Side::Buy,
                    offset: Offset::None,
                    order_type: OrderType::Limit,
                    price: Some(dec!(110)),
                    quantity: dec!(100),
                    client_order_id: None,
                },
                1000,
            )
            .unwrap();

        // One-tick limit-up bar (open == high == low == close == limit_up == 110): buy must NOT fill.
        let limit_up_bar = make_bar("600519.SH", 2000, dec!(110), dec!(110), dec!(110), dec!(110), dec!(5000), Some(dec!(110)), Some(dec!(90)));
        let fills = broker.on_bar(&limit_up_bar).unwrap();
        assert!(fills.is_empty());

        // Normal bar fills the buy order.
        let normal_bar = make_bar("600519.SH", 3000, dec!(108), dec!(110), dec!(107), dec!(109), dec!(10000), Some(dec!(121)), Some(dec!(99)));
        let fills = broker.on_bar(&normal_bar).unwrap();
        assert_eq!(fills.len(), 1);
        assert_eq!(fills[0].price, dec!(108)); // gap down below 110 -> open 108

        // Unfreeze via DayClose, then submit sell @ 98.
        broker
            .on_day_close(&DayClose {
                trading_date: "2025-01-03".to_string(),
                timestamp: 3500,
                settle_prices: BTreeMap::new(),
            })
            .unwrap();

        broker
            .submit_order(
                OrderRequest {
                    strategy_id: "s1".to_string(),
                    symbol: "600519.SH".to_string(),
                    side: Side::Sell,
                    offset: Offset::None,
                    order_type: OrderType::Limit,
                    price: Some(dec!(98)),
                    quantity: dec!(100),
                    client_order_id: None,
                },
                3500,
            )
            .unwrap();

        // One-tick limit-down bar (open == high == low == close == limit_down == 98.1): sell must NOT fill.
        let limit_down_bar = make_bar("600519.SH", 4000, dec!(98.1), dec!(98.1), dec!(98.1), dec!(98.1), dec!(5000), Some(dec!(119.9)), Some(dec!(98.1)));
        let fills = broker.on_bar(&limit_down_bar).unwrap();
        assert!(fills.is_empty());
    }

    #[test]
    fn partial_fill_respects_bar_volume_ratio() {
        let mut cfg = BrokerConfig::default();
        cfg.slippage_bps = dec!(0);
        cfg.max_volume_ratio = dec!(0.10); // max 10% of bar volume
        let mut broker = SimulatedBroker::new(cfg);
        broker.register_instrument(stock_instrument());

        let bar0 = make_bar("600519.SH", 1000, dec!(50), dec!(50), dec!(50), dec!(50), dec!(5000), None, None);
        broker.on_bar(&bar0).unwrap();

        // Order 500 shares.
        let order = broker
            .submit_order(
                OrderRequest {
                    strategy_id: "s1".to_string(),
                    symbol: "600519.SH".to_string(),
                    side: Side::Buy,
                    offset: Offset::None,
                    order_type: OrderType::Limit,
                    price: Some(dec!(50)),
                    quantity: dec!(500),
                    client_order_id: None,
                },
                1000,
            )
            .unwrap();

        // Bar 1 volume = 2500 -> 10% = 250 -> rounded down to lot_size 100 => 200 shares filled.
        let bar1 = make_bar("600519.SH", 2000, dec!(50), dec!(51), dec!(49), dec!(50), dec!(2500), None, None);
        let fills1 = broker.on_bar(&bar1).unwrap();
        assert_eq!(fills1.len(), 1);
        assert_eq!(fills1[0].quantity, dec!(200));
        assert_eq!(broker.orders()[0].status, OrderStatus::PartiallyFilled);
        assert_eq!(broker.orders()[0].filled_quantity, dec!(200));

        // Bar 2 volume = 5000 -> 10% = 500 -> fills remaining 300 shares.
        let bar2 = make_bar("600519.SH", 3000, dec!(50), dec!(51), dec!(49), dec!(50), dec!(5000), None, None);
        let fills2 = broker.on_bar(&bar2).unwrap();
        assert_eq!(fills2.len(), 1);
        assert_eq!(fills2[0].quantity, dec!(300));
        assert_eq!(broker.orders()[0].status, OrderStatus::Filled);
        assert_eq!(broker.orders()[0].order_id, order.order_id);
        assert_eq!(broker.orders()[0].filled_quantity, dec!(500));
    }

    #[test]
    fn stock_lot_size_validation_and_corporate_action() {
        let mut cfg = BrokerConfig::default();
        cfg.slippage_bps = dec!(0);
        let mut broker = SimulatedBroker::new(cfg);
        broker.register_instrument(stock_instrument());

        // Non-multiple of 100 lot size must be rejected.
        let bad_req = OrderRequest {
            strategy_id: "s1".to_string(),
            symbol: "600519.SH".to_string(),
            side: Side::Buy,
            offset: Offset::None,
            order_type: OrderType::Limit,
            price: Some(dec!(100)),
            quantity: dec!(150),
            client_order_id: None,
        };
        assert!(matches!(
            broker.submit_order(bad_req, 1000).unwrap_err(),
            QuantError::InvalidLotSize { .. }
        ));

        // Buy 100 shares @ 100.
        broker
            .submit_order(
                OrderRequest {
                    strategy_id: "s1".to_string(),
                    symbol: "600519.SH".to_string(),
                    side: Side::Buy,
                    offset: Offset::None,
                    order_type: OrderType::Limit,
                    price: Some(dec!(100)),
                    quantity: dec!(100),
                    client_order_id: None,
                },
                1000,
            )
            .unwrap();
        let bar1 = make_bar("600519.SH", 2000, dec!(100), dec!(101), dec!(99), dec!(100), dec!(10000), None, None);
        broker.on_bar(&bar1).unwrap();

        let cash_before = broker.account().cash;
        // Apply corporate action: 2.00 cash dividend per share + 10送2 (0.20 bonus shares).
        broker
            .on_corporate_action(&CorporateAction {
                symbol: "600519.SH".to_string(),
                timestamp: 3000,
                cash_dividend_per_share: dec!(2),
                stock_dividend_ratio: dec!(0.2),
                split_ratio: dec!(1),
            })
            .unwrap();

        assert_eq!(broker.account().cash, cash_before + dec!(200));
        let pos = broker.get_position("s1", "600519.SH", Side::Buy).unwrap();
        assert_eq!(pos.quantity, dec!(120));
    }

    #[test]
    fn futures_margin_dual_positions_and_daily_mark_to_market() {
        let mut cfg = BrokerConfig::default();
        cfg.slippage_bps = dec!(0);
        cfg.future_commission_rate = dec!(0.0001);
        cfg.future_close_today_rate = dec!(0.001); // 10x higher close-today rate
        let mut broker = SimulatedBroker::new(cfg);
        broker.register_instrument(future_instrument());

        let bar0 = make_bar("IF2506.CFFEX", 1000, dec!(4000), dec!(4010), dec!(3990), dec!(4000), dec!(5000), None, None);
        broker.on_bar(&bar0).unwrap();

        // Strategy A opens 2 Long contracts; Strategy B opens 1 Short contract simultaneously (dual-position isolation).
        broker
            .submit_order(
                OrderRequest {
                    strategy_id: "fut_long".to_string(),
                    symbol: "IF2506.CFFEX".to_string(),
                    side: Side::Buy,
                    offset: Offset::Open,
                    order_type: OrderType::Limit,
                    price: Some(dec!(4000)),
                    quantity: dec!(2),
                    client_order_id: None,
                },
                1000,
            )
            .unwrap();

        broker
            .submit_order(
                OrderRequest {
                    strategy_id: "fut_short".to_string(),
                    symbol: "IF2506.CFFEX".to_string(),
                    side: Side::Sell,
                    offset: Offset::Open,
                    order_type: OrderType::Limit,
                    price: Some(dec!(4000)),
                    quantity: dec!(1),
                    client_order_id: None,
                },
                1000,
            )
            .unwrap();

        // Fill on bar T=2000 @ 4000, close @ 4050.
        let bar1 = make_bar("IF2506.CFFEX", 2000, dec!(4000), dec!(4060), dec!(3995), dec!(4050), dec!(5000), None, None);
        let fills = broker.on_bar(&bar1).unwrap();
        assert_eq!(fills.len(), 2);

        // Long margin: 2 * 4000 * 300 * 0.12 = 288_000
        // Short margin: 1 * 4000 * 300 * 0.12 = 144_000
        let long_pos = broker.get_position("fut_long", "IF2506.CFFEX", Side::Buy).unwrap();
        let short_pos = broker.get_position("fut_short", "IF2506.CFFEX", Side::Sell).unwrap();
        assert_eq!(long_pos.margin_used, dec!(288000));
        assert_eq!(short_pos.margin_used, dec!(144000));
        assert_eq!(broker.account().margin_used, dec!(432000));

        // Unrealized PnL at close 4050:
        // Long: +50 * 2 * 300 = +30_000; Short: -50 * 1 * 300 = -15_000; Net = +15_000.
        assert_eq!(long_pos.unrealized_pnl, dec!(30000));
        assert_eq!(short_pos.unrealized_pnl, dec!(-15000));
        assert_eq!(broker.account().unrealized_pnl, dec!(15000));

        let equity_before_mtm = broker.account().total_equity;

        // DayClose daily mark-to-market at settle_price = 4050.
        let mut settle = BTreeMap::new();
        settle.insert("IF2506.CFFEX".to_string(), dec!(4050));
        broker
            .on_day_close(&DayClose {
                trading_date: "2025-01-02".to_string(),
                timestamp: 2500,
                settle_prices: settle,
            })
            .unwrap();

        // Equity must remain strictly invariant across MTM settlement!
        assert_eq!(broker.account().total_equity, equity_before_mtm);
        let long_after = broker.get_position("fut_long", "IF2506.CFFEX", Side::Buy).unwrap();
        assert_eq!(long_after.avg_cost, dec!(4050));
        assert_eq!(long_after.unrealized_pnl, dec!(0));
        assert_eq!(long_after.yesterday_quantity, dec!(2));
        assert_eq!(long_after.today_quantity, dec!(0));
        // New margin at 4050: 2 * 4050 * 300 * 0.12 = 291_600.
        assert_eq!(long_after.margin_used, dec!(291600));
    }

    #[test]
    fn risk_max_position_pct_and_drawdown_circuit_breaker() {
        let mut cfg = BrokerConfig::default();
        cfg.initial_capital = dec!(100000);
        cfg.slippage_bps = dec!(0);
        cfg.max_position_pct = Some(dec!(0.50)); // max 50,000 notional per order
        cfg.max_drawdown_halt_pct = Some(dec!(0.08)); // halt new opens at >= 8% drawdown
        let mut broker = SimulatedBroker::new(cfg);
        broker.register_instrument(stock_instrument());

        let bar0 = make_bar("600519.SH", 1000, dec!(100), dec!(100), dec!(100), dec!(100), dec!(50000), None, None);
        broker.on_bar(&bar0).unwrap();

        // 1. Order notional = 600 * 100 = 60,000 > 50% of 100,000 -> rejected.
        let oversized = OrderRequest {
            strategy_id: "s1".to_string(),
            symbol: "600519.SH".to_string(),
            side: Side::Buy,
            offset: Offset::None,
            order_type: OrderType::Limit,
            price: Some(dec!(100)),
            quantity: dec!(600),
            client_order_id: None,
        };
        assert!(matches!(
            broker.submit_order(oversized, 1000).unwrap_err(),
            QuantError::RiskRejected(_)
        ));

        // 2. Order notional = 500 * 100 = 50,000 <= 50% -> accepted.
        let ok_buy = OrderRequest {
            strategy_id: "s1".to_string(),
            symbol: "600519.SH".to_string(),
            side: Side::Buy,
            offset: Offset::None,
            order_type: OrderType::Limit,
            price: Some(dec!(100)),
            quantity: dec!(500),
            client_order_id: None,
        };
        broker.submit_order(ok_buy, 1000).unwrap();

        // Fill @ 100, then price plunges to 80 -> unrealized PnL = -10,000 (~10% drawdown >= 8%).
        let bar1 = make_bar("600519.SH", 2000, dec!(100), dec!(100), dec!(80), dec!(80), dec!(50000), None, None);
        broker.on_bar(&bar1).unwrap();
        assert!(broker.is_circuit_breaker_tripped());

        // Unfreeze T+1 shares via DayClose.
        broker
            .on_day_close(&DayClose {
                trading_date: "2025-01-02".to_string(),
                timestamp: 2500,
                settle_prices: BTreeMap::new(),
            })
            .unwrap();

        // 3. New Buy order must be halted by circuit breaker.
        let blocked_buy = OrderRequest {
            strategy_id: "s1".to_string(),
            symbol: "600519.SH".to_string(),
            side: Side::Buy,
            offset: Offset::None,
            order_type: OrderType::Limit,
            price: Some(dec!(80)),
            quantity: dec!(100),
            client_order_id: None,
        };
        assert!(matches!(
            broker.submit_order(blocked_buy, 3000).unwrap_err(),
            QuantError::RiskRejected(_)
        ));

        // 4. Closing Sell order must STILL be allowed even while circuit breaker is tripped.
        let allowed_sell = OrderRequest {
            strategy_id: "s1".to_string(),
            symbol: "600519.SH".to_string(),
            side: Side::Sell,
            offset: Offset::None,
            order_type: OrderType::Limit,
            price: Some(dec!(80)),
            quantity: dec!(500),
            client_order_id: None,
        };
        let sell_ord = broker.submit_order(allowed_sell, 3000).unwrap();
        assert_eq!(sell_ord.status, OrderStatus::Pending);
    }

    #[test]
    fn futures_forced_liquidation_on_maintenance_margin_breach() {
        let mut cfg = BrokerConfig::default();
        cfg.initial_capital = dec!(350000);
        cfg.slippage_bps = dec!(0);
        cfg.maintenance_margin_ratio = dec!(0.75);
        let mut broker = SimulatedBroker::new(cfg);
        broker.register_instrument(future_instrument());

        let bar0 = make_bar("IF2506.CFFEX", 1000, dec!(4000), dec!(4000), dec!(4000), dec!(4000), dec!(5000), None, None);
        broker.on_bar(&bar0).unwrap();

        // Open 2 Long contracts @ 4000 -> margin_used = 2 * 4000 * 300 * 0.12 = 288,000.
        broker
            .submit_order(
                OrderRequest {
                    strategy_id: "fut_lev".to_string(),
                    symbol: "IF2506.CFFEX".to_string(),
                    side: Side::Buy,
                    offset: Offset::Open,
                    order_type: OrderType::Limit,
                    price: Some(dec!(4000)),
                    quantity: dec!(2),
                    client_order_id: None,
                },
                1000,
            )
            .unwrap();

        let bar1 = make_bar("IF2506.CFFEX", 2000, dec!(4000), dec!(4000), dec!(3990), dec!(4000), dec!(5000), None, None);
        let fills1 = broker.on_bar(&bar1).unwrap();
        assert_eq!(fills1.len(), 1);
        assert_eq!(broker.account().margin_used, dec!(288000));

        // Crash price to 3700:
        // Unrealized PnL = (3700 - 4000) * 2 * 300 = -180,000.
        // Total equity ~ 350,000 - 180,000 = 170,000 < maintenance margin (288,000 * 0.75 = 216,000).
        // Broker must automatically force-liquidate the position!
        let crash_bar = make_bar("IF2506.CFFEX", 3000, dec!(3700), dec!(3700), dec!(3700), dec!(3700), dec!(5000), None, None);
        let liq_fills = broker.on_bar(&crash_bar).unwrap();
        assert_eq!(liq_fills.len(), 1);
        assert_eq!(liq_fills[0].side, Side::Sell);
        assert_eq!(liq_fills[0].offset, Offset::Close);
        assert_eq!(liq_fills[0].quantity, dec!(2));
        assert_eq!(liq_fills[0].price, dec!(3700));
        assert!(broker.get_position("fut_lev", "IF2506.CFFEX", Side::Buy).is_none());
        assert_eq!(broker.account().margin_used, dec!(0));
    }
}
