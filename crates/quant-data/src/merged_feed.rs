use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};

use quant_core::{timestamp_to_date, DataFeed, DayClose, Instrument, MarketEvent, Timestamp};
use rust_decimal::Decimal;

/// Wrapper for min-heap ordering of `(timestamp, priority, stream_index)`.
#[derive(Debug, Clone)]
struct HeapItem {
    event: MarketEvent,
    stream_idx: usize,
}

impl PartialEq for HeapItem {
    fn eq(&self, other: &Self) -> bool {
        self.event.timestamp() == other.event.timestamp()
            && self.event.priority() == other.event.priority()
            && self.stream_idx == other.stream_idx
    }
}

impl Eq for HeapItem {}

impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reverse ordering so BinaryHeap behaves as a min-heap.
        other
            .event
            .timestamp()
            .cmp(&self.event.timestamp())
            .then_with(|| other.event.priority().cmp(&self.event.priority()))
            .then_with(|| other.stream_idx.cmp(&self.stream_idx))
    }
}

/// Multi-symbol K-way merge streaming feed powered by `BinaryHeap`.
/// Automatically emits `MarketEvent::DayClose` whenever the trading date rolls over,
/// carrying daily `settle_prices` for futures mark-to-market and triggering stock T+1 unfreeze.
pub struct MergedDataFeed {
    instruments: Vec<Instrument>,
    streams: Vec<VecDeque<MarketEvent>>,
    heap: BinaryHeap<HeapItem>,
    current_date: Option<String>,
    last_bar_ts_of_day: Timestamp,
    daily_settle_prices: BTreeMap<String, Decimal>,
    pending_day_close: Option<MarketEvent>,
    final_day_close_emitted: bool,
}

impl MergedDataFeed {
    pub fn new(instruments: Vec<Instrument>, mut streams: Vec<VecDeque<MarketEvent>>) -> Self {
        let mut heap = BinaryHeap::new();
        for (idx, stream) in streams.iter_mut().enumerate() {
            if let Some(ev) = stream.pop_front() {
                heap.push(HeapItem {
                    event: ev,
                    stream_idx: idx,
                });
            }
        }
        Self {
            instruments,
            streams,
            heap,
            current_date: None,
            last_bar_ts_of_day: 0,
            daily_settle_prices: BTreeMap::new(),
            pending_day_close: None,
            final_day_close_emitted: false,
        }
    }

    fn pop_next_raw(&mut self) -> Option<MarketEvent> {
        let item = self.heap.pop()?;
        if let Some(next_ev) = self.streams[item.stream_idx].pop_front() {
            self.heap.push(HeapItem {
                event: next_ev,
                stream_idx: item.stream_idx,
            });
        }
        Some(item.event)
    }

    fn build_day_close(&mut self, date: String) -> MarketEvent {
        let settle_prices = std::mem::take(&mut self.daily_settle_prices);
        // Place DayClose 1ms after the last observed bar of that trading day.
        MarketEvent::DayClose(DayClose {
            trading_date: date,
            timestamp: self.last_bar_ts_of_day + 1,
            settle_prices,
        })
    }
}

impl DataFeed for MergedDataFeed {
    fn next_event(&mut self) -> Option<MarketEvent> {
        if let Some(dc) = self.pending_day_close.take() {
            return Some(dc);
        }

        // Check if the next event belongs to a new trading date; if so, emit DayClose first.
        if let Some(next_item) = self.heap.peek() {
            let next_ts = next_item.event.timestamp();
            let next_date = timestamp_to_date(next_ts)
                .map(|d| d.format("%Y-%m-%d").to_string())
                .unwrap_or_default();

            if let Some(ref cur_date) = self.current_date {
                if !next_date.is_empty() && &next_date != cur_date {
                    let closing_date = cur_date.clone();
                    self.current_date = Some(next_date);
                    return Some(self.build_day_close(closing_date));
                }
            } else if !next_date.is_empty() {
                self.current_date = Some(next_date);
            }
        } else {
            // Stream exhausted: emit final DayClose once.
            if !self.final_day_close_emitted {
                if let Some(last_date) = self.current_date.take() {
                    self.final_day_close_emitted = true;
                    return Some(self.build_day_close(last_date));
                }
            }
            return None;
        }

        let ev = self.pop_next_raw()?;
        match &ev {
            MarketEvent::Bar(bar) => {
                self.last_bar_ts_of_day = self.last_bar_ts_of_day.max(bar.timestamp);
                let settle = bar.settle_price.unwrap_or(bar.close);
                self.daily_settle_prices.insert(bar.symbol.clone(), settle);
            }
            MarketEvent::Tick(tick) => {
                self.last_bar_ts_of_day = self.last_bar_ts_of_day.max(tick.timestamp);
                self.daily_settle_prices
                    .insert(tick.symbol.clone(), tick.last_price);
            }
            _ => {}
        }

        Some(ev)
    }

    fn peek_timestamp(&self) -> Option<Timestamp> {
        if let Some(ref dc) = self.pending_day_close {
            return Some(dc.timestamp());
        }
        self.heap.peek().map(|item| item.event.timestamp())
    }

    fn instruments(&self) -> &[Instrument] {
        &self.instruments
    }
}
