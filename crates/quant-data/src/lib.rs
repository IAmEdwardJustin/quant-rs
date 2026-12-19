pub mod csv_io;
pub mod merged_feed;
pub mod pit;

pub use pit::{build_adjusted_bar_series, AdjustedBarView, PointInTimeUniverse, UniverseMember};

pub use csv_io::{
    default_instruments, ensure_default_dataset, generate_synthetic_series, import_custom_csv,
    load_bars_from_csv, load_merged_feed, load_merged_feed_range, parse_flexible_timestamp,
    resample_bars, write_bars_to_csv,
};
pub use merged_feed::MergedDataFeed;

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::str::FromStr;

    use quant_core::{AssetClass, DataFeed, Instrument, MarketEvent};
    use rust_decimal::Decimal;

    use super::*;

    #[test]
    fn k_way_merge_is_strictly_chronological_with_day_close() {
        let instruments = default_instruments();
        let (bars_a, _) = generate_synthetic_series(&instruments[0], 11, Decimal::from(100));
        let (bars_b, _) = generate_synthetic_series(&instruments[2], 22, Decimal::from(3800));

        let s_a: VecDeque<MarketEvent> = bars_a.into_iter().take(5).map(MarketEvent::Bar).collect();
        let s_b: VecDeque<MarketEvent> = bars_b.into_iter().take(5).map(MarketEvent::Bar).collect();

        let mut feed = MergedDataFeed::new(
            vec![instruments[0].clone(), instruments[2].clone()],
            vec![s_a, s_b],
        );

        let mut prev_ts = i64::MIN;
        let mut bar_count = 0;
        let mut day_close_count = 0;
        while let Some(ev) = feed.next_event() {
            assert!(ev.timestamp() >= prev_ts);
            prev_ts = ev.timestamp();
            match ev {
                MarketEvent::Bar(_) => bar_count += 1,
                MarketEvent::DayClose(dc) => {
                    day_close_count += 1;
                    assert!(!dc.settle_prices.is_empty());
                }
                _ => {}
            }
        }
        assert_eq!(bar_count, 10);
        assert_eq!(day_close_count, 5);
    }

    #[test]
    fn custom_csv_import_and_resampling_preserve_decimal_precision() {
        let tmp_dir = std::env::temp_dir().join("quant_rs_import_test");
        let _ = std::fs::remove_dir_all(&tmp_dir);

        let csv_sample = "trade_date,open,high,low,close,vol\n\
            20250102,100.00,105.50,99.10,104.25,12000\n\
            20250103,104.50,108.00,103.00,107.75,15000\n";

        let inst = Instrument {
            symbol: "300750.SZ".to_string(),
            name: "宁德时代".to_string(),
            exchange: "SZSE".to_string(),
            asset_class: AssetClass::Stock {
                t_plus_n: 1,
                lot_size: Decimal::from(100),
            },
            price_tick: Decimal::from_str("0.01").unwrap(),
            price_limit_pct: Some(Decimal::from_str("0.20").unwrap()),
        };

        let count = import_custom_csv(&tmp_dir, inst, csv_sample).unwrap();
        assert_eq!(count, 2);

        let loaded = load_bars_from_csv(&tmp_dir.join("300750.SZ.csv")).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].close, Decimal::from_str("104.25").unwrap());

        // Resample into 1-week bucket merges both bars cleanly.
        let weekly = resample_bars(&loaded, 7 * 86_400_000);
        assert_eq!(weekly.len(), 1);
        assert_eq!(weekly[0].open, Decimal::from_str("100.00").unwrap());
        assert_eq!(weekly[0].high, Decimal::from_str("108.00").unwrap());
        assert_eq!(weekly[0].low, Decimal::from_str("99.10").unwrap());
        assert_eq!(weekly[0].close, Decimal::from_str("107.75").unwrap());
        assert_eq!(weekly[0].volume, Decimal::from(27_000));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
