use std::collections::HashMap;

use quant_core::{QuantError, QuantResult, Strategy};
use quant_strategies::{
    builtin_strategy_metas, DualMaStockParams, DualMaStockStrategy, FuturesBreakoutParams,
    FuturesTrendBreakoutStrategy, StrategyMeta,
};

type StrategyFactory =
    Box<dyn Fn(String, serde_json::Value) -> QuantResult<Box<dyn Strategy>> + Send + Sync>;

/// Thread-safe registry mapping strategy names to factory closures.
pub struct StrategyRegistry {
    factories: HashMap<String, StrategyFactory>,
    metas: Vec<StrategyMeta>,
}

impl Default for StrategyRegistry {
    fn default() -> Self {
        Self::with_builtins()
    }
}

impl StrategyRegistry {
    pub fn new() -> Self {
        Self {
            factories: HashMap::new(),
            metas: Vec::new(),
        }
    }

    pub fn with_builtins() -> Self {
        let mut reg = Self::new();
        reg.register("dual_ma_stock", |id, val| {
            let params: DualMaStockParams = serde_json::from_value(val)
                .map_err(|e| QuantError::ConfigError(format!("invalid dual_ma_stock params: {e}")))?;
            Ok(Box::new(DualMaStockStrategy::new(id, params)?))
        });
        reg.register("futures_trend_breakout", |id, val| {
            let params: FuturesBreakoutParams = serde_json::from_value(val).map_err(|e| {
                QuantError::ConfigError(format!("invalid futures_trend_breakout params: {e}"))
            })?;
            Ok(Box::new(FuturesTrendBreakoutStrategy::new(id, params)?))
        });
        reg.metas = builtin_strategy_metas();
        reg
    }

    pub fn register<F>(&mut self, name: impl Into<String>, factory: F)
    where
        F: Fn(String, serde_json::Value) -> QuantResult<Box<dyn Strategy>> + Send + Sync + 'static,
    {
        self.factories.insert(name.into(), Box::new(factory));
    }

    pub fn create(
        &self,
        name: &str,
        id: String,
        params: serde_json::Value,
    ) -> QuantResult<Box<dyn Strategy>> {
        let factory = self
            .factories
            .get(name)
            .ok_or_else(|| QuantError::ConfigError(format!("unknown strategy: {name}")))?;
        factory(id, params)
    }

    pub fn list_metas(&self) -> &[StrategyMeta] {
        &self.metas
    }
}
