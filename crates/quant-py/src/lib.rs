use std::collections::HashMap;
use std::path::Path;
use std::str::FromStr;

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyModule};
use quant_broker::BrokerConfig;
use quant_core::{
    Account, Bar, Fill, Offset, OrderRequest, OrderType, Position, QuantError, QuantResult, Side,
    Strategy, StrategyContext, Timestamp,
};
use quant_data::load_merged_feed;
use quant_engine::BacktestEngine;
use quant_strategies::StrategyMeta;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;

fn dec_to_f64(d: Decimal) -> f64 {
    d.to_f64().unwrap_or(0.0)
}

fn parse_side(s: &str) -> Result<Side, String> {
    match s.to_ascii_lowercase().as_str() {
        "buy" | "long" => Ok(Side::Buy),
        "sell" | "short" => Ok(Side::Sell),
        _ => Err(format!("invalid side: {s} (expected 'buy' or 'sell')")),
    }
}

fn parse_offset(s: &str) -> Result<Offset, String> {
    match s.to_ascii_lowercase().as_str() {
        "none" | "" => Ok(Offset::None),
        "open" => Ok(Offset::Open),
        "close" => Ok(Offset::Close),
        "close_today" | "closetoday" => Ok(Offset::CloseToday),
        "close_yesterday" | "closeyesterday" => Ok(Offset::CloseYesterday),
        _ => Err(format!("invalid offset: {s}")),
    }
}

fn parse_order_type(s: &str) -> Result<OrderType, String> {
    match s.to_ascii_lowercase().as_str() {
        "market" => Ok(OrderType::Market),
        "limit" => Ok(OrderType::Limit),
        _ => Err(format!(
            "invalid order_type: {s} (expected 'market' or 'limit')"
        )),
    }
}

#[pyclass(name = "Bar")]
#[derive(Clone)]
pub struct PyBar {
    #[pyo3(get)]
    pub symbol: String,
    #[pyo3(get)]
    pub timestamp: Timestamp,
    #[pyo3(get)]
    pub open: f64,
    #[pyo3(get)]
    pub high: f64,
    #[pyo3(get)]
    pub low: f64,
    #[pyo3(get)]
    pub close: f64,
    #[pyo3(get)]
    pub volume: f64,
    #[pyo3(get)]
    pub turnover: f64,
    #[pyo3(get)]
    pub settle_price: Option<f64>,
    #[pyo3(get)]
    pub limit_up: Option<f64>,
    #[pyo3(get)]
    pub limit_down: Option<f64>,
}

impl From<&Bar> for PyBar {
    fn from(b: &Bar) -> Self {
        Self {
            symbol: b.symbol.clone(),
            timestamp: b.timestamp,
            open: dec_to_f64(b.open),
            high: dec_to_f64(b.high),
            low: dec_to_f64(b.low),
            close: dec_to_f64(b.close),
            volume: dec_to_f64(b.volume),
            turnover: dec_to_f64(b.turnover),
            settle_price: b.settle_price.map(dec_to_f64),
            limit_up: b.limit_up.map(dec_to_f64),
            limit_down: b.limit_down.map(dec_to_f64),
        }
    }
}

#[pyclass(name = "Fill")]
#[derive(Clone)]
pub struct PyFill {
    #[pyo3(get)]
    pub fill_id: u64,
    #[pyo3(get)]
    pub order_id: u64,
    #[pyo3(get)]
    pub strategy_id: String,
    #[pyo3(get)]
    pub symbol: String,
    #[pyo3(get)]
    pub side: String,
    #[pyo3(get)]
    pub price: f64,
    #[pyo3(get)]
    pub quantity: f64,
    #[pyo3(get)]
    pub commission: f64,
    #[pyo3(get)]
    pub stamp_duty: f64,
    #[pyo3(get)]
    pub realized_pnl: f64,
    #[pyo3(get)]
    pub timestamp: Timestamp,
}

impl From<&Fill> for PyFill {
    fn from(f: &Fill) -> Self {
        Self {
            fill_id: f.fill_id,
            order_id: f.order_id,
            strategy_id: f.strategy_id.clone(),
            symbol: f.symbol.clone(),
            side: f.side.to_string().to_ascii_lowercase(),
            price: dec_to_f64(f.price),
            quantity: dec_to_f64(f.quantity),
            commission: dec_to_f64(f.commission),
            stamp_duty: dec_to_f64(f.stamp_duty),
            realized_pnl: dec_to_f64(f.realized_pnl),
            timestamp: f.timestamp,
        }
    }
}

#[pyclass(name = "Position")]
#[derive(Clone)]
pub struct PyPosition {
    #[pyo3(get)]
    pub strategy_id: String,
    #[pyo3(get)]
    pub symbol: String,
    #[pyo3(get)]
    pub side: String,
    #[pyo3(get)]
    pub quantity: f64,
    #[pyo3(get)]
    pub available_quantity: f64,
    #[pyo3(get)]
    pub frozen_quantity: f64,
    #[pyo3(get)]
    pub avg_cost: f64,
    #[pyo3(get)]
    pub last_price: f64,
    #[pyo3(get)]
    pub market_value: f64,
    #[pyo3(get)]
    pub margin_used: f64,
    #[pyo3(get)]
    pub unrealized_pnl: f64,
    #[pyo3(get)]
    pub realized_pnl: f64,
}

impl From<&Position> for PyPosition {
    fn from(p: &Position) -> Self {
        Self {
            strategy_id: p.strategy_id.clone(),
            symbol: p.symbol.clone(),
            side: p.side.to_string().to_ascii_lowercase(),
            quantity: dec_to_f64(p.quantity),
            available_quantity: dec_to_f64(p.available_quantity),
            frozen_quantity: dec_to_f64(p.frozen_quantity),
            avg_cost: dec_to_f64(p.avg_cost),
            last_price: dec_to_f64(p.last_price),
            market_value: dec_to_f64(p.market_value),
            margin_used: dec_to_f64(p.margin_used),
            unrealized_pnl: dec_to_f64(p.unrealized_pnl),
            realized_pnl: dec_to_f64(p.realized_pnl),
        }
    }
}

#[pyclass(name = "Account")]
#[derive(Clone)]
pub struct PyAccount {
    #[pyo3(get)]
    pub initial_capital: f64,
    #[pyo3(get)]
    pub cash: f64,
    #[pyo3(get)]
    pub available_cash: f64,
    #[pyo3(get)]
    pub frozen_cash: f64,
    #[pyo3(get)]
    pub margin_used: f64,
    #[pyo3(get)]
    pub total_equity: f64,
    #[pyo3(get)]
    pub realized_pnl: f64,
    #[pyo3(get)]
    pub unrealized_pnl: f64,
    #[pyo3(get)]
    pub total_commission: f64,
    #[pyo3(get)]
    pub total_stamp_duty: f64,
}

impl From<&Account> for PyAccount {
    fn from(a: &Account) -> Self {
        Self {
            initial_capital: dec_to_f64(a.initial_capital),
            cash: dec_to_f64(a.cash),
            available_cash: dec_to_f64(a.available_cash),
            frozen_cash: dec_to_f64(a.frozen_cash),
            margin_used: dec_to_f64(a.margin_used),
            total_equity: dec_to_f64(a.total_equity),
            realized_pnl: dec_to_f64(a.realized_pnl),
            unrealized_pnl: dec_to_f64(a.unrealized_pnl),
            total_commission: dec_to_f64(a.total_commission),
            total_stamp_duty: dec_to_f64(a.total_stamp_duty),
        }
    }
}

#[pyclass(name = "OrderRequest")]
#[derive(Clone)]
pub struct PyOrderRequest {
    #[pyo3(get, set)]
    pub strategy_id: String,
    #[pyo3(get, set)]
    pub symbol: String,
    #[pyo3(get, set)]
    pub side: String,
    #[pyo3(get, set)]
    pub offset: String,
    #[pyo3(get, set)]
    pub order_type: String,
    #[pyo3(get, set)]
    pub price: Option<String>,
    #[pyo3(get, set)]
    pub quantity: String,
    #[pyo3(get, set)]
    pub client_order_id: Option<String>,
}

#[pymethods]
impl PyOrderRequest {
    #[new]
    #[pyo3(signature = (strategy_id, symbol, side, quantity, order_type="market", price=None, offset="none", client_order_id=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        strategy_id: String,
        symbol: String,
        side: String,
        quantity: &Bound<'_, PyAny>,
        order_type: &str,
        price: Option<&Bound<'_, PyAny>>,
        offset: &str,
        client_order_id: Option<String>,
    ) -> PyResult<Self> {
        let qty_str = quantity.str()?.to_string();
        let price_str = match price {
            Some(p) if !p.is_none() => Some(p.str()?.to_string()),
            _ => None,
        };
        Ok(Self {
            strategy_id,
            symbol,
            side,
            offset: offset.to_string(),
            order_type: order_type.to_string(),
            price: price_str,
            quantity: qty_str,
            client_order_id,
        })
    }
}

impl PyOrderRequest {
    fn to_core(&self) -> Result<OrderRequest, String> {
        let side = parse_side(&self.side)?;
        let offset = parse_offset(&self.offset)?;
        let order_type = parse_order_type(&self.order_type)?;
        let quantity = Decimal::from_str(self.quantity.trim())
            .map_err(|e| format!("invalid quantity '{}': {e}", self.quantity))?;
        let price = match &self.price {
            Some(p) => Some(
                Decimal::from_str(p.trim())
                    .map_err(|e| format!("invalid price '{p}': {e}"))?,
            ),
            None => None,
        };
        Ok(OrderRequest {
            strategy_id: self.strategy_id.clone(),
            symbol: self.symbol.clone(),
            side,
            offset,
            order_type,
            price,
            quantity,
            client_order_id: self.client_order_id.clone(),
        })
    }
}

/// Safe callback context passed into Python strategy methods.
/// Buffers submitted orders and forwards them to the Rust `StrategyContext` immediately after return.
#[pyclass(name = "StrategyContext")]
pub struct PyStrategyContext {
    current_time: Timestamp,
    account: PyAccount,
    positions: HashMap<(String, String), PyPosition>,
    pending_orders: Vec<OrderRequest>,
}

#[pymethods]
impl PyStrategyContext {
    pub fn current_time(&self) -> Timestamp {
        self.current_time
    }

    pub fn get_account(&self) -> PyAccount {
        self.account.clone()
    }

    #[pyo3(signature = (symbol, side="buy"))]
    pub fn get_position(&self, symbol: &str, side: &str) -> Option<PyPosition> {
        self.positions
            .get(&(symbol.to_string(), side.to_ascii_lowercase()))
            .cloned()
    }

    pub fn submit_order(&mut self, req: &Bound<'_, PyAny>) -> PyResult<()> {
        let py_req = if let Ok(r) = req.extract::<PyOrderRequest>() {
            r
        } else {
            let strategy_id: String = req.getattr("strategy_id")?.extract()?;
            let symbol: String = req.getattr("symbol")?.extract()?;
            let side: String = req.getattr("side")?.extract()?;
            let quantity: String = req.getattr("quantity")?.str()?.to_string();
            let order_type: String = req
                .getattr("order_type")
                .and_then(|v| v.extract())
                .unwrap_or_else(|_| "market".to_string());
            let offset: String = req
                .getattr("offset")
                .and_then(|v| v.extract())
                .unwrap_or_else(|_| "none".to_string());
            let price: Option<String> = match req.getattr("price") {
                Ok(v) if !v.is_none() => Some(v.str()?.to_string()),
                _ => None,
            };
            let client_order_id: Option<String> = match req.getattr("client_order_id") {
                Ok(v) if !v.is_none() => Some(v.extract()?),
                _ => None,
            };
            PyOrderRequest {
                strategy_id,
                symbol,
                side,
                offset,
                order_type,
                price,
                quantity,
                client_order_id,
            }
        };
        let core_req = py_req.to_core().map_err(PyValueError::new_err)?;
        self.pending_orders.push(core_req);
        Ok(())
    }
}

/// Rust `Strategy` adapter wrapping a Python strategy object (`Py<PyAny>`).
/// Safely acquires the GIL during `on_bar` and `on_fill` callbacks.
pub struct PyStrategyAdapter {
    id: String,
    py_strategy: Py<PyAny>,
    watched_symbols: Vec<String>,
}

impl PyStrategyAdapter {
    pub fn new(id: String, py_strategy: Py<PyAny>, watched_symbols: Vec<String>) -> Self {
        Self {
            id,
            py_strategy,
            watched_symbols,
        }
    }

    /// Dynamically import a `.py` file and instantiate its `BaseStrategy` subclass.
    pub fn from_python_file(
        strategy_id: String,
        file_path: &Path,
        class_name: Option<&str>,
        params: &serde_json::Value,
    ) -> QuantResult<Self> {
        let abs_path = file_path
            .canonicalize()
            .map_err(|e| QuantError::ConfigError(format!("cannot resolve {:?}: {e}", file_path)))?;
        let strategies_dir = abs_path
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let file_str = abs_path.to_string_lossy().to_string();
        let params_json = serde_json::to_string(params)
            .map_err(|e| QuantError::ConfigError(format!("serialize params failed: {e}")))?;

        let watched_symbol = params
            .get("symbol")
            .and_then(|v| v.as_str())
            .map(|s| vec![s.to_string()])
            .unwrap_or_default();

        let py_obj = Python::with_gil(|py| -> PyResult<Py<PyAny>> {
            // Ensure strategies directory is on sys.path so `from base import BaseStrategy` works.
            let sys = py.import("sys")?;
            let path_list = sys.getattr("path")?;
            let already_in: bool = path_list.call_method1("__contains__", (&strategies_dir,))?.extract()?;
            if !already_in && !strategies_dir.is_empty() {
                path_list.call_method1("insert", (0, &strategies_dir))?;
            }

            let importlib_util = py.import("importlib.util")?;
            let mod_name = format!(
                "quant_user_strat_{}",
                abs_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("custom")
            );
            let spec = importlib_util.call_method1("spec_from_file_location", (&mod_name, &file_str))?;
            if spec.is_none() {
                return Err(PyValueError::new_err(format!(
                    "failed to load python spec from {file_str}"
                )));
            }
            let module = importlib_util.call_method1("module_from_spec", (&spec,))?;
            let loader = spec.getattr("loader")?;
            loader.call_method1("exec_module", (&module,))?;

            let json_mod = py.import("json")?;
            let py_params = json_mod.call_method1("loads", (&params_json,))?;

            // Resolve strategy class: explicit name > STRATEGY_CLASS attribute > first BaseStrategy subclass.
            let cls = if let Some(cname) = class_name {
                module.getattr(cname)?
            } else if module.hasattr("STRATEGY_CLASS")? {
                module.getattr("STRATEGY_CLASS")?
            } else {
                let inspect = py.import("inspect")?;
                let members = inspect.call_method1("getmembers", (&module,))?;
                let mut found = None;
                for item in members.try_iter()? {
                    let tuple = item?;
                    let name: String = tuple.get_item(0)?.extract()?;
                    let obj = tuple.get_item(1)?;
                    if inspect.call_method1("isclass", (&obj,))?.extract::<bool>()?
                        && name != "BaseStrategy"
                        && obj.hasattr("on_bar")?
                    {
                        found = Some(obj);
                        break;
                    }
                }
                found.ok_or_else(|| {
                    PyValueError::new_err(format!("no Strategy class found in {file_str}"))
                })?
            };

            let instance = cls.call1((&strategy_id, py_params))?;
            Ok(instance.unbind())
        })
        .map_err(|e| QuantError::StrategyError {
            strategy_id: strategy_id.clone(),
            message: format!("python load error: {e}"),
        })?;

        Ok(Self::new(strategy_id, py_obj, watched_symbol))
    }

    fn build_py_ctx(
        &self,
        bar_symbol: Option<&str>,
        ctx: &dyn StrategyContext,
    ) -> PyStrategyContext {
        let mut positions = HashMap::new();
        let mut symbols_to_check = self.watched_symbols.clone();
        if let Some(sym) = bar_symbol {
            if !symbols_to_check.iter().any(|s| s == sym) {
                symbols_to_check.push(sym.to_string());
            }
        }
        for sym in &symbols_to_check {
            for side in [Side::Buy, Side::Sell] {
                if let Some(pos) = ctx.get_position(&self.id, sym, side) {
                    positions.insert(
                        (sym.clone(), side.to_string().to_ascii_lowercase()),
                        PyPosition::from(pos),
                    );
                }
            }
        }
        PyStrategyContext {
            current_time: ctx.current_time(),
            account: PyAccount::from(ctx.get_account()),
            positions,
            pending_orders: Vec::new(),
        }
    }
}

impl Strategy for PyStrategyAdapter {
    fn id(&self) -> &str {
        &self.id
    }

    fn on_bar(&mut self, bar: &Bar, ctx: &mut dyn StrategyContext) -> QuantResult<()> {
        let py_ctx_data = self.build_py_ctx(Some(&bar.symbol), ctx);
        let py_bar = PyBar::from(bar);

        let submitted = Python::with_gil(|py| -> PyResult<Vec<OrderRequest>> {
            let py_ctx = Py::new(py, py_ctx_data)?;
            let py_bar_obj = Py::new(py, py_bar)?;
            self.py_strategy
                .bind(py)
                .call_method1("on_bar", (py_bar_obj, py_ctx.bind(py)))?;
            let orders = py_ctx.borrow(py).pending_orders.clone();
            Ok(orders)
        })
        .map_err(|e| QuantError::StrategyError {
            strategy_id: self.id.clone(),
            message: format!("python on_bar error: {e}"),
        })?;

        for req in submitted {
            let _ = ctx.submit_order(req);
        }
        Ok(())
    }

    fn on_fill(&mut self, fill: &Fill, ctx: &mut dyn StrategyContext) -> QuantResult<()> {
        let py_ctx_data = self.build_py_ctx(Some(&fill.symbol), ctx);
        let py_fill = PyFill::from(fill);

        let submitted = Python::with_gil(|py| -> PyResult<Vec<OrderRequest>> {
            let strat = self.py_strategy.bind(py);
            if !strat.hasattr("on_fill")? {
                return Ok(Vec::new());
            }
            let py_ctx = Py::new(py, py_ctx_data)?;
            let py_fill_obj = Py::new(py, py_fill)?;
            strat.call_method1("on_fill", (py_fill_obj, py_ctx.bind(py)))?;
            let orders = py_ctx.borrow(py).pending_orders.clone();
            Ok(orders)
        })
        .map_err(|e| QuantError::StrategyError {
            strategy_id: self.id.clone(),
            message: format!("python on_fill error: {e}"),
        })?;

        for req in submitted {
            let _ = ctx.submit_order(req);
        }
        Ok(())
    }
}

/// Discover all user Python strategies in `strategies_dir` (skipping `base.py` and `__init__.py`).
pub fn discover_python_strategies(strategies_dir: &Path) -> Vec<StrategyMeta> {
    let mut metas = Vec::new();
    let Ok(entries) = std::fs::read_dir(strategies_dir) else {
        return metas;
    };

    let dir_str = strategies_dir
        .canonicalize()
        .unwrap_or_else(|_| strategies_dir.to_path_buf())
        .to_string_lossy()
        .to_string();

    Python::with_gil(|py| {
        if let Ok(sys) = py.import("sys") {
            if let Ok(path_list) = sys.getattr("path") {
                let already = path_list
                    .call_method1("__contains__", (&dir_str,))
                    .and_then(|v| v.extract::<bool>())
                    .unwrap_or(false);
                if !already {
                    let _ = path_list.call_method1("insert", (0, &dir_str));
                }
            }
        }

        let Ok(importlib_util) = py.import("importlib.util") else {
            return;
        };
        let Ok(json_mod) = py.import("json") else {
            return;
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("py") {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            if stem == "base" || stem == "__init__" || stem.starts_with('_') {
                continue;
            }

            let file_str = path.to_string_lossy().to_string();
            let mod_name = format!("quant_meta_{stem}");
            let meta_opt = (|| -> PyResult<Option<StrategyMeta>> {
                let spec =
                    importlib_util.call_method1("spec_from_file_location", (&mod_name, &file_str))?;
                if spec.is_none() {
                    return Ok(None);
                }
                let module = importlib_util.call_method1("module_from_spec", (&spec,))?;
                spec.getattr("loader")?.call_method1("exec_module", (&module,))?;
                if module.hasattr("STRATEGY_META")? {
                    let meta_dict = module.getattr("STRATEGY_META")?;
                    let dumped: String = json_mod.call_method1("dumps", (meta_dict,))?.extract()?;
                    let val: serde_json::Value =
                        serde_json::from_str(&dumped).unwrap_or(serde_json::Value::Null);
                    let display_name = val
                        .get("display_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&stem)
                        .to_string();
                    let description = val
                        .get("description")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Python 自定义量化策略")
                        .to_string();
                    let default_params = val
                        .get("default_params")
                        .cloned()
                        .unwrap_or_else(|| serde_json::json!({"symbol": "600519.SH"}));
                    return Ok(Some(StrategyMeta {
                        name: stem.clone(),
                        display_name,
                        kind: "python".to_string(),
                        description,
                        default_params,
                        source_path: Some(file_str.clone()),
                    }));
                }
                Ok(Some(StrategyMeta {
                    name: stem.clone(),
                    display_name: format!("{stem} (Python)"),
                    kind: "python".to_string(),
                    description: "Python 自定义量化策略".to_string(),
                    default_params: serde_json::json!({"symbol": "600519.SH"}),
                    source_path: Some(file_str.clone()),
                }))
            })();

            if let Ok(Some(meta)) = meta_opt {
                metas.push(meta);
            }
        }
    });

    metas.sort_by(|a, b| a.name.cmp(&b.name));
    metas
}

/// Run a backtest directly from Python using one or more Python strategy instances.
/// Returns the complete `BacktestReport` serialized as a JSON string.
#[pyfunction]
#[pyo3(signature = (strategies, data_dir="data", symbols=vec![], initial_capital="1000000", slippage_bps="2", latency_ms=50))]
fn run_backtest(
    py: Python<'_>,
    strategies: Vec<Py<PyAny>>,
    data_dir: &str,
    symbols: Vec<String>,
    initial_capital: &str,
    slippage_bps: &str,
    latency_ms: i64,
) -> PyResult<String> {
    let mut broker_cfg = BrokerConfig::default();
    broker_cfg.initial_capital = Decimal::from_str(initial_capital)
        .map_err(|e| PyValueError::new_err(format!("invalid initial_capital: {e}")))?;
    broker_cfg.slippage_bps = Decimal::from_str(slippage_bps)
        .map_err(|e| PyValueError::new_err(format!("invalid slippage_bps: {e}")))?;

    let mut adapters: Vec<Box<dyn Strategy>> = Vec::with_capacity(strategies.len());
    for (idx, strat_obj) in strategies.into_iter().enumerate() {
        let strat_id = strat_obj
            .bind(py)
            .getattr("id")
            .and_then(|v| v.extract::<String>())
            .unwrap_or_else(|_| format!("py_strat_{idx}"));
        let watched = strat_obj
            .bind(py)
            .getattr("params")
            .ok()
            .and_then(|p| p.downcast_into::<PyDict>().ok())
            .and_then(|d| d.get_item("symbol").ok().flatten())
            .and_then(|v| v.extract::<String>().ok())
            .map(|s| vec![s])
            .unwrap_or_default();
        adapters.push(Box::new(PyStrategyAdapter::new(
            strat_id, strat_obj, watched,
        )));
    }

    let mut feed = load_merged_feed(Path::new(data_dir), &symbols)
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    let mut engine = BacktestEngine::new(broker_cfg, adapters, latency_ms);
    let report = engine
        .run(&mut feed)
        .map_err(|e| PyValueError::new_err(e.to_string()))?;

    serde_json::to_string(&report).map_err(|e| PyValueError::new_err(e.to_string()))
}

/// Python module `quant_rs` exposed via PyO3 + maturin.
#[pymodule]
fn quant_rs(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyBar>()?;
    m.add_class::<PyFill>()?;
    m.add_class::<PyPosition>()?;
    m.add_class::<PyAccount>()?;
    m.add_class::<PyOrderRequest>()?;
    m.add_class::<PyStrategyContext>()?;
    m.add_function(wrap_pyfunction!(run_backtest, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_engine_can_load_and_run_python_strategy_file() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let py_file = workspace_root.join("python/strategies/bollinger_reversion.py");
        let data_dir = workspace_root.join("data");

        let params = serde_json::json!({
            "symbol": "600519.SH",
            "window": 15,
            "num_std": 1.5,
            "order_quantity": "100"
        });
        let adapter = PyStrategyAdapter::from_python_file(
            "py_boll_test".to_string(),
            &py_file,
            None,
            &params,
        )
        .expect("failed to load bollinger_reversion.py");

        let mut feed = load_merged_feed(&data_dir, &["600519.SH".to_string()]).unwrap();
        let mut engine = BacktestEngine::new(BrokerConfig::default(), vec![Box::new(adapter)], 50);
        let report = engine.run(&mut feed).expect("python backtest failed");

        assert!(!report.equity_curve.is_empty());
        assert!(report.metrics.total_trades > 0);
    }
}
