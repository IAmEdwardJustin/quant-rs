pub mod error;
pub mod events;
pub mod traits;
pub mod types;

pub use error::{QuantError, QuantResult};
pub use events::{CorporateAction, DayClose, FuturesRollover, MarketEvent};
pub use traits::{Broker, DataFeed, Strategy, StrategyContext};
pub use types::{
    timestamp_to_date, timestamp_to_datetime, Account, AssetClass, Bar, Fill, FillId, Instrument,
    Offset, Order, OrderId, OrderRequest, OrderStatus, OrderType, Position, PositionKey, Side,
    Tick, Timestamp,
};

/// Re-export `Decimal` so downstream crates share the exact same financial decimal type.
pub use rust_decimal::Decimal;

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn assert_send<T: Send + ?Sized>() {}

    #[test]
    fn core_traits_are_send() {
        assert_send::<dyn DataFeed>();
        assert_send::<dyn StrategyContext>();
        assert_send::<dyn Strategy>();
        assert_send::<dyn Broker>();
    }

    #[test]
    fn instrument_helpers_work_with_decimal() {
        let stock = Instrument {
            symbol: "600519.SH".to_string(),
            name: "Kweichow Moutai".to_string(),
            exchange: "SSE".to_string(),
            asset_class: AssetClass::Stock {
                t_plus_n: 1,
                lot_size: Decimal::from(100),
            },
            price_tick: Decimal::from_str("0.01").unwrap(),
            price_limit_pct: Some(Decimal::from_str("0.10").unwrap()),
        };
        assert!(stock.is_stock());
        assert_eq!(stock.multiplier(), Decimal::ONE);
        assert_eq!(stock.margin_rate(), Decimal::ONE);

        let future = Instrument {
            symbol: "IF2506.CFFEX".to_string(),
            name: "CSI 300 Index Future".to_string(),
            exchange: "CFFEX".to_string(),
            asset_class: AssetClass::Future {
                multiplier: Decimal::from(300),
                margin_rate: Decimal::from_str("0.12").unwrap(),
                expire_ts: 1750406400000,
            },
            price_tick: Decimal::from_str("0.2").unwrap(),
            price_limit_pct: Some(Decimal::from_str("0.10").unwrap()),
        };
        assert!(future.is_future());
        assert_eq!(future.multiplier(), Decimal::from(300));
        assert_eq!(future.margin_rate(), Decimal::from_str("0.12").unwrap());
    }
}
