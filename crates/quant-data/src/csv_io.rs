use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::Path;
use std::str::FromStr;

use chrono::{Datelike, NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
use quant_core::{
    AssetClass, Bar, CorporateAction, Instrument, MarketEvent, QuantError, QuantResult, Timestamp,
};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Flat CSV row schema for storing and loading OHLCV bars with exact Decimal strings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BarCsvRow {
    pub symbol: String,
    pub timestamp: i64,
    pub open: String,
    pub high: String,
    pub low: String,
    pub close: String,
    pub volume: String,
    pub turnover: String,
    pub settle_price: String,
    pub open_interest: String,
    pub limit_up: String,
    pub limit_down: String,
}

impl From<&Bar> for BarCsvRow {
    fn from(b: &Bar) -> Self {
        Self {
            symbol: b.symbol.clone(),
            timestamp: b.timestamp,
            open: b.open.to_string(),
            high: b.high.to_string(),
            low: b.low.to_string(),
            close: b.close.to_string(),
            volume: b.volume.to_string(),
            turnover: b.turnover.to_string(),
            settle_price: b.settle_price.map(|v| v.to_string()).unwrap_or_default(),
            open_interest: b.open_interest.map(|v| v.to_string()).unwrap_or_default(),
            limit_up: b.limit_up.map(|v| v.to_string()).unwrap_or_default(),
            limit_down: b.limit_down.map(|v| v.to_string()).unwrap_or_default(),
        }
    }
}

fn parse_dec(s: &str, field: &str) -> QuantResult<Decimal> {
    Decimal::from_str(s.trim())
        .map_err(|e| QuantError::DataError(format!("invalid decimal for {field}='{s}': {e}")))
}

fn parse_opt_dec(s: &str, field: &str) -> QuantResult<Option<Decimal>> {
    let t = s.trim();
    if t.is_empty() {
        Ok(None)
    } else {
        parse_dec(t, field).map(Some)
    }
}

/// Parse flexible date/timestamp formats from Yahoo Finance, Tushare, AkShare, or quant-rs CSVs.
pub fn parse_flexible_timestamp(raw: &str) -> QuantResult<Timestamp> {
    let s = raw.trim().trim_matches('"');
    if s.is_empty() {
        return Err(QuantError::DataError("empty timestamp".to_string()));
    }
    if let Ok(num) = s.parse::<i64>() {
        if s.len() >= 13 {
            return Ok(num);
        }
        if s.len() == 10 {
            return Ok(num * 1000);
        }
        if s.len() == 8 {
            // YYYYMMDD (e.g., Tushare trade_date)
            let d = NaiveDate::parse_from_str(s, "%Y%m%d")
                .map_err(|e| QuantError::DataError(format!("invalid YYYYMMDD '{s}': {e}")))?;
            return Ok(Utc
                .from_utc_datetime(&d.and_time(NaiveTime::from_hms_opt(7, 0, 0).unwrap()))
                .timestamp_millis());
        }
    }
    let normalized = s.replace('/', "-");
    if normalized.len() >= 10 {
        if let Ok(d) = NaiveDate::parse_from_str(&normalized[..10], "%Y-%m-%d") {
            return Ok(Utc
                .from_utc_datetime(&d.and_time(NaiveTime::from_hms_opt(7, 0, 0).unwrap()))
                .timestamp_millis());
        }
    }
    Err(QuantError::DataError(format!(
        "unrecognized date/timestamp format: '{s}'"
    )))
}

/// Write a slice of `Bar`s to a CSV file.
pub fn write_bars_to_csv(path: &Path, bars: &[Bar]) -> QuantResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| QuantError::DataError(format!("create_dir_all failed: {e}")))?;
    }
    let mut wtr = csv::Writer::from_path(path)
        .map_err(|e| QuantError::DataError(format!("open csv writer failed: {e}")))?;
    for bar in bars {
        wtr.serialize(BarCsvRow::from(bar))
            .map_err(|e| QuantError::DataError(format!("csv serialize failed: {e}")))?;
    }
    wtr.flush()
        .map_err(|e| QuantError::DataError(format!("csv flush failed: {e}")))?;
    Ok(())
}

/// Load a sorted list of `Bar`s from a CSV file using exact `Decimal` parsing.
pub fn load_bars_from_csv(path: &Path) -> QuantResult<Vec<Bar>> {
    let mut rdr = csv::Reader::from_path(path)
        .map_err(|e| QuantError::DataError(format!("open csv {:?} failed: {e}", path)))?;
    let mut bars = Vec::new();
    for rec in rdr.deserialize::<BarCsvRow>() {
        let row = rec.map_err(|e| QuantError::DataError(format!("csv row parse failed: {e}")))?;
        bars.push(Bar {
            symbol: row.symbol,
            timestamp: row.timestamp,
            open: parse_dec(&row.open, "open")?,
            high: parse_dec(&row.high, "high")?,
            low: parse_dec(&row.low, "low")?,
            close: parse_dec(&row.close, "close")?,
            volume: parse_dec(&row.volume, "volume")?,
            turnover: parse_dec(&row.turnover, "turnover")?,
            settle_price: parse_opt_dec(&row.settle_price, "settle_price")?,
            open_interest: parse_opt_dec(&row.open_interest, "open_interest")?,
            limit_up: parse_opt_dec(&row.limit_up, "limit_up")?,
            limit_down: parse_opt_dec(&row.limit_down, "limit_down")?,
        });
    }
    bars.sort_by_key(|b| b.timestamp);
    Ok(bars)
}

/// Import real-world CSV market data (compatible with Tushare, AkShare, Yahoo Finance, TradingView,
/// or quant-rs headers), normalize into `data/<symbol>.csv`, and register in `data/instruments.json`.
pub fn import_custom_csv(
    data_dir: &Path,
    instrument: Instrument,
    csv_content: &str,
) -> QuantResult<usize> {
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(csv_content.as_bytes());

    let headers: Vec<String> = rdr
        .headers()
        .map_err(|e| QuantError::DataError(format!("read csv headers failed: {e}")))?
        .iter()
        .map(|h| h.trim().trim_start_matches('\u{feff}').to_ascii_lowercase())
        .collect();

    let find_col = |aliases: &[&str]| -> Option<usize> {
        headers
            .iter()
            .position(|h| aliases.iter().any(|a| h == a))
    };

    let i_date = find_col(&["timestamp", "date", "time", "datetime", "trade_date", "日期", "时间"])
        .ok_or_else(|| {
            QuantError::DataError("CSV missing date/timestamp column".to_string())
        })?;
    let i_open = find_col(&["open", "开盘", "开盘价"])
        .ok_or_else(|| QuantError::DataError("CSV missing open column".to_string()))?;
    let i_high = find_col(&["high", "最高", "最高价"])
        .ok_or_else(|| QuantError::DataError("CSV missing high column".to_string()))?;
    let i_low = find_col(&["low", "最低", "最低价"])
        .ok_or_else(|| QuantError::DataError("CSV missing low column".to_string()))?;
    let i_close = find_col(&["close", "adj close", "收盘", "收盘价"])
        .ok_or_else(|| QuantError::DataError("CSV missing close column".to_string()))?;
    let i_vol = find_col(&["volume", "vol", "成交量"]);
    let i_turnover = find_col(&["turnover", "amount", "成交额"]);
    let i_settle = find_col(&["settle_price", "settle", "结算价"]);
    let i_oi = find_col(&["open_interest", "oi", "持仓量"]);
    let i_up = find_col(&["limit_up", "涨停价"]);
    let i_dn = find_col(&["limit_down", "跌停价"]);

    let mut by_ts: BTreeMap<Timestamp, Bar> = BTreeMap::new();
    let mult = instrument.multiplier();

    for rec in rdr.records() {
        let row = rec.map_err(|e| QuantError::DataError(format!("csv record error: {e}")))?;
        let raw_date = row.get(i_date).unwrap_or("");
        let Ok(ts) = parse_flexible_timestamp(raw_date) else {
            continue;
        };
        let open = parse_dec(row.get(i_open).unwrap_or(""), "open")?;
        let high = parse_dec(row.get(i_high).unwrap_or(""), "high")?;
        let low = parse_dec(row.get(i_low).unwrap_or(""), "low")?;
        let close = parse_dec(row.get(i_close).unwrap_or(""), "close")?;
        let volume = match i_vol.and_then(|i| row.get(i)) {
            Some(v) if !v.trim().is_empty() => parse_dec(v, "volume")?,
            _ => Decimal::from(100_000),
        };
        let turnover = match i_turnover.and_then(|i| row.get(i)) {
            Some(v) if !v.trim().is_empty() => parse_dec(v, "turnover")?,
            _ => (close * volume * mult).round_dp(2),
        };
        let settle_price = match i_settle.and_then(|i| row.get(i)) {
            Some(v) => parse_opt_dec(v, "settle_price")?,
            None => None,
        };
        let open_interest = match i_oi.and_then(|i| row.get(i)) {
            Some(v) => parse_opt_dec(v, "open_interest")?,
            None => None,
        };
        let limit_up = match i_up.and_then(|i| row.get(i)) {
            Some(v) => parse_opt_dec(v, "limit_up")?,
            None => None,
        };
        let limit_down = match i_dn.and_then(|i| row.get(i)) {
            Some(v) => parse_opt_dec(v, "limit_down")?,
            None => None,
        };

        by_ts.insert(
            ts,
            Bar {
                symbol: instrument.symbol.clone(),
                timestamp: ts,
                open,
                high,
                low,
                close,
                volume,
                turnover,
                settle_price,
                open_interest,
                limit_up,
                limit_down,
            },
        );
    }

    let bars: Vec<Bar> = by_ts.into_values().collect();
    if bars.is_empty() {
        return Err(QuantError::DataError(
            "no valid OHLCV bars parsed from uploaded CSV".to_string(),
        ));
    }

    fs::create_dir_all(data_dir)
        .map_err(|e| QuantError::DataError(format!("create data_dir failed: {e}")))?;
    let csv_path = data_dir.join(format!("{}.csv", instrument.symbol));
    write_bars_to_csv(&csv_path, &bars)?;

    // Persist instrument metadata in data/instruments.json
    let reg_path = data_dir.join("instruments.json");
    let mut custom_list: Vec<Instrument> = if reg_path.exists() {
        let raw = fs::read_to_string(&reg_path).unwrap_or_default();
        serde_json::from_str(&raw).unwrap_or_default()
    } else {
        Vec::new()
    };
    custom_list.retain(|i| i.symbol != instrument.symbol);
    custom_list.push(instrument);
    let json_out = serde_json::to_string_pretty(&custom_list)
        .map_err(|e| QuantError::DataError(format!("serialize instruments.json failed: {e}")))?;
    fs::write(&reg_path, json_out)
        .map_err(|e| QuantError::DataError(format!("write instruments.json failed: {e}")))?;

    Ok(bars.len())
}

/// Lossless Decimal OHLCV resampling into fixed-duration time buckets (e.g. 5m = 300_000 ms).
pub fn resample_bars(bars: &[Bar], bucket_ms: i64) -> Vec<Bar> {
    if bucket_ms <= 0 || bars.is_empty() {
        return bars.to_vec();
    }
    let mut grouped: BTreeMap<i64, Vec<&Bar>> = BTreeMap::new();
    for bar in bars {
        let bucket = (bar.timestamp / bucket_ms) * bucket_ms;
        grouped.entry(bucket).or_default().push(bar);
    }
    grouped
        .into_iter()
        .map(|(bucket_ts, group)| {
            let first = group.first().unwrap();
            let last = group.last().unwrap();
            let high = group.iter().map(|b| b.high).max().unwrap();
            let low = group.iter().map(|b| b.low).min().unwrap();
            let volume: Decimal = group.iter().map(|b| b.volume).sum();
            let turnover: Decimal = group.iter().map(|b| b.turnover).sum();
            Bar {
                symbol: first.symbol.clone(),
                timestamp: bucket_ts,
                open: first.open,
                high,
                low,
                close: last.close,
                volume,
                turnover,
                settle_price: last.settle_price,
                open_interest: last.open_interest,
                limit_up: last.limit_up,
                limit_down: last.limit_down,
            }
        })
        .collect()
}

/// Default universe of 2 China A-share stocks and 2 China futures contracts.
pub fn default_instruments() -> Vec<Instrument> {
    vec![
        Instrument {
            symbol: "600519.SH".to_string(),
            name: "贵州茅台".to_string(),
            exchange: "SSE".to_string(),
            asset_class: AssetClass::Stock {
                t_plus_n: 1,
                lot_size: Decimal::from(100),
            },
            price_tick: Decimal::from_str("0.01").unwrap(),
            price_limit_pct: Some(Decimal::from_str("0.10").unwrap()),
        },
        Instrument {
            symbol: "000001.SZ".to_string(),
            name: "平安银行".to_string(),
            exchange: "SZSE".to_string(),
            asset_class: AssetClass::Stock {
                t_plus_n: 1,
                lot_size: Decimal::from(100),
            },
            price_tick: Decimal::from_str("0.01").unwrap(),
            price_limit_pct: Some(Decimal::from_str("0.10").unwrap()),
        },
        Instrument {
            symbol: "IF2506.CFFEX".to_string(),
            name: "沪深300股指期货".to_string(),
            exchange: "CFFEX".to_string(),
            asset_class: AssetClass::Future {
                multiplier: Decimal::from(300),
                margin_rate: Decimal::from_str("0.12").unwrap(),
                expire_ts: Utc
                    .with_ymd_and_hms(2025, 12, 31, 7, 0, 0)
                    .unwrap()
                    .timestamp_millis(),
            },
            price_tick: Decimal::from_str("0.2").unwrap(),
            price_limit_pct: Some(Decimal::from_str("0.10").unwrap()),
        },
        Instrument {
            symbol: "RB2510.SHFE".to_string(),
            name: "螺纹钢主力".to_string(),
            exchange: "SHFE".to_string(),
            asset_class: AssetClass::Future {
                multiplier: Decimal::from(10),
                margin_rate: Decimal::from_str("0.10").unwrap(),
                expire_ts: Utc
                    .with_ymd_and_hms(2025, 12, 31, 7, 0, 0)
                    .unwrap()
                    .timestamp_millis(),
            },
            price_tick: Decimal::from(1),
            price_limit_pct: Some(Decimal::from_str("0.08").unwrap()),
        },
    ]
}

struct SimpleRng(u64);

impl SimpleRng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0
    }

    fn next_signed_unit(&mut self) -> Decimal {
        let v = (self.next_u64() % 20001) as i64 - 10000;
        Decimal::new(v, 4)
    }
}

fn trading_days_2025() -> Vec<NaiveDate> {
    let mut days = Vec::new();
    let mut d = NaiveDate::from_ymd_opt(2025, 1, 2).unwrap();
    let end = NaiveDate::from_ymd_opt(2025, 12, 31).unwrap();
    while d <= end {
        if !matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
            days.push(d);
        }
        d = d.succ_opt().unwrap();
    }
    days
}

fn round_to_tick(price: Decimal, tick: Decimal) -> Decimal {
    if tick <= Decimal::ZERO {
        return price.round_dp(2);
    }
    ((price / tick).round() * tick).round_dp(2)
}

pub fn generate_synthetic_series(
    instrument: &Instrument,
    seed: u64,
    start_price: Decimal,
) -> (Vec<Bar>, Vec<CorporateAction>) {
    let days = trading_days_2025();
    let mut rng = SimpleRng::new(seed);
    let mut bars = Vec::with_capacity(days.len());
    let mut actions = Vec::new();

    let mut prev_close = start_price;
    let limit_pct = instrument
        .price_limit_pct
        .unwrap_or(Decimal::from_str("0.10").unwrap());
    let tick = instrument.price_tick;
    let is_future = instrument.is_future();
    let mut oi = Decimal::from(85_000);

    for (idx, day) in days.iter().enumerate() {
        let ts = Utc
            .from_utc_datetime(&day.and_time(NaiveTime::from_hms_opt(7, 0, 0).unwrap()))
            .timestamp_millis();

        let limit_up = round_to_tick(prev_close * (Decimal::ONE + limit_pct), tick);
        let limit_down = round_to_tick(prev_close * (Decimal::ONE - limit_pct), tick);

        if !is_future && idx == 120 {
            let cash_div = (prev_close * Decimal::from_str("0.015").unwrap()).round_dp(2);
            actions.push(CorporateAction {
                symbol: instrument.symbol.clone(),
                timestamp: ts,
                cash_dividend_per_share: cash_div,
                stock_dividend_ratio: Decimal::ZERO,
                split_ratio: Decimal::ONE,
            });
            prev_close = (prev_close - cash_div).max(tick);
        }

        let (open, high, low, close, volume) = if idx == 60 {
            (limit_up, limit_up, limit_up, limit_up, Decimal::from(8_000))
        } else if idx == 160 {
            (
                limit_down,
                limit_down,
                limit_down,
                limit_down,
                Decimal::from(6_000),
            )
        } else {
            let phase = (idx % 80) as i64;
            let trend_drift = if phase < 40 {
                Decimal::from_str("0.0022").unwrap()
            } else {
                Decimal::from_str("-0.0018").unwrap()
            };
            let gap_pct = rng.next_signed_unit() * Decimal::from_str("0.008").unwrap();
            let body_pct = trend_drift + rng.next_signed_unit() * Decimal::from_str("0.022").unwrap();
            let wick_up = rng.next_signed_unit().abs() * Decimal::from_str("0.012").unwrap();
            let wick_dn = rng.next_signed_unit().abs() * Decimal::from_str("0.012").unwrap();

            let open = round_to_tick(prev_close * (Decimal::ONE + gap_pct), tick)
                .clamp(limit_down, limit_up);
            let close = round_to_tick(open * (Decimal::ONE + body_pct), tick)
                .clamp(limit_down, limit_up);
            let high = round_to_tick(open.max(close) * (Decimal::ONE + wick_up), tick)
                .clamp(open.max(close), limit_up);
            let low = round_to_tick(open.min(close) * (Decimal::ONE - wick_dn), tick)
                .clamp(limit_down, open.min(close));

            let base_vol = if is_future {
                Decimal::from(45_000)
            } else {
                Decimal::from(180_000)
            };
            let vol_mult = Decimal::ONE + rng.next_signed_unit() * Decimal::from_str("0.4").unwrap();
            let volume = (base_vol * vol_mult).trunc().max(Decimal::from(1000));
            (open, high, low, close, volume)
        };

        let settle_price = if is_future {
            Some(round_to_tick(
                (open + high + low + close) / Decimal::from(4),
                tick,
            ))
        } else {
            None
        };

        let open_interest = if is_future {
            oi = (oi + rng.next_signed_unit() * Decimal::from(2_000))
                .trunc()
                .max(Decimal::from(10_000));
            Some(oi)
        } else {
            None
        };

        let turnover = (close * volume * instrument.multiplier()).round_dp(2);

        bars.push(Bar {
            symbol: instrument.symbol.clone(),
            timestamp: ts,
            open,
            high,
            low,
            close,
            volume,
            turnover,
            settle_price,
            open_interest,
            limit_up: Some(limit_up),
            limit_down: Some(limit_down),
        });

        prev_close = close;
    }

    (bars, actions)
}

/// Ensure default datasets exist and merge any custom instruments registered in `data/instruments.json`.
pub fn ensure_default_dataset(data_dir: &Path) -> QuantResult<Vec<Instrument>> {
    let mut instruments = default_instruments();
    let specs: [(&str, u64, &str); 4] = [
        ("600519.SH", 101, "1520.00"),
        ("000001.SZ", 202, "11.50"),
        ("IF2506.CFFEX", 303, "3850.0"),
        ("RB2510.SHFE", 404, "3420"),
    ];

    fs::create_dir_all(data_dir)
        .map_err(|e| QuantError::DataError(format!("create data_dir failed: {e}")))?;

    for inst in &instruments {
        let csv_path = data_dir.join(format!("{}.csv", inst.symbol));
        if !csv_path.exists() {
            let (_, seed, start_str) = specs
                .iter()
                .find(|(s, _, _)| *s == inst.symbol)
                .copied()
                .unwrap_or((&inst.symbol, 999, "100.00"));
            let start_price = Decimal::from_str(start_str).unwrap();
            let (bars, _) = generate_synthetic_series(inst, seed, start_price);
            write_bars_to_csv(&csv_path, &bars)?;
        }
    }

    let reg_path = data_dir.join("instruments.json");
    if reg_path.exists() {
        if let Ok(raw) = fs::read_to_string(&reg_path) {
            if let Ok(custom_list) = serde_json::from_str::<Vec<Instrument>>(&raw) {
                for custom in custom_list {
                    if let Some(pos) = instruments.iter().position(|i| i.symbol == custom.symbol) {
                        instruments[pos] = custom;
                    } else {
                        instruments.push(custom);
                    }
                }
            }
        }
    }

    Ok(instruments)
}

/// Load a `MergedDataFeed` for the requested `symbols` and optional `[start_ts, end_ts]` window.
pub fn load_merged_feed_range(
    data_dir: &Path,
    symbols: &[String],
    start_ts: Option<Timestamp>,
    end_ts: Option<Timestamp>,
) -> QuantResult<crate::merged_feed::MergedDataFeed> {
    let all_instruments = ensure_default_dataset(data_dir)?;
    let selected_instruments: Vec<Instrument> = all_instruments
        .into_iter()
        .filter(|i| symbols.is_empty() || symbols.contains(&i.symbol))
        .collect();

    let mut streams = Vec::with_capacity(selected_instruments.len());
    for inst in &selected_instruments {
        let csv_path = data_dir.join(format!("{}.csv", inst.symbol));
        let bars = load_bars_from_csv(&csv_path)?;
        let mut q = VecDeque::with_capacity(bars.len());
        for bar in bars {
            if let Some(s) = start_ts {
                if bar.timestamp < s {
                    continue;
                }
            }
            if let Some(e) = end_ts {
                if bar.timestamp > e {
                    continue;
                }
            }
            q.push_back(MarketEvent::Bar(bar));
        }
        streams.push(q);
    }

    Ok(crate::merged_feed::MergedDataFeed::new(
        selected_instruments,
        streams,
    ))
}

/// Load a `MergedDataFeed` across the full date range for `symbols`.
pub fn load_merged_feed(
    data_dir: &Path,
    symbols: &[String],
) -> QuantResult<crate::merged_feed::MergedDataFeed> {
    load_merged_feed_range(data_dir, symbols, None, None)
}
