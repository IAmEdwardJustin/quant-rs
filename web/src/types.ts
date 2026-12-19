export type ColorScheme = 'cn' | 'us'; // cn: 红涨绿跌, us: 绿涨红跌

export interface InstrumentDto {
  symbol: string;
  name: string;
  exchange: string;
  asset_class:
    | { type: 'stock'; t_plus_n: number; lot_size: string }
    | { type: 'future'; multiplier: string; margin_rate: string; expire_ts: number };
  price_tick: string;
  price_limit_pct?: string | null;
}

export interface StrategyMetaDto {
  name: string;
  display_name: string;
  kind: 'rust' | 'python' | string;
  description: string;
  default_params: Record<string, unknown>;
  source_path?: string | null;
}

export interface ChartBarDto {
  time: string;
  timestamp: number;
  open: number;
  high: number;
  low: number;
  close: number;
  volume: number;
  settle_price?: number | null;
  limit_up?: number | null;
  limit_down?: number | null;
  ma5?: number | null;
  ma20?: number | null;
  boll_upper?: number | null;
  boll_mid?: number | null;
  boll_lower?: number | null;
  rsi14?: number | null;
}

export interface PerformanceMetricsDto {
  initial_capital: string;
  final_equity: string;
  total_return: string;
  annualized_return: string;
  sharpe_ratio: string;
  calmar_ratio: string;
  max_drawdown: string;
  win_rate: string;
  profit_loss_ratio: string;
  total_trades: number;
  closing_trades: number;
  total_commission: string;
  total_stamp_duty: string;
  benchmark_return?: string | null;
  excess_return?: string | null;
  alpha?: string | null;
  beta?: string | null;
  information_ratio?: string | null;
}

export interface MonthlyReturnDto {
  year_month: string;
  return_pct: string;
}

export interface StrategyAttributionDto {
  strategy_id: string;
  total_fills: number;
  closing_trades: number;
  win_rate: string;
  realized_pnl: string;
  total_commission: string;
  total_stamp_duty: string;
  net_pnl: string;
}

export interface CorrelationMatrixDto {
  strategy_ids: string[];
  matrix: string[][];
}

export interface EquityChartPointDto {
  date: string;
  timestamp: number;
  equity: number;
  cash: number;
  margin_used: number;
  drawdown_pct: number;
}

export interface OrderDto {
  order_id: number;
  strategy_id: string;
  symbol: string;
  side: string;
  offset: string;
  order_type: string;
  price?: string | null;
  quantity: string;
  filled_quantity: string;
  avg_fill_price: string;
  status: string;
  created_at: number;
  updated_at: number;
  reject_reason?: string | null;
  client_order_id?: string | null;
}

export interface FillDto {
  fill_id: number;
  order_id: number;
  strategy_id: string;
  symbol: string;
  side: string;
  offset: string;
  price: string;
  price_num: number;
  quantity: string;
  commission: string;
  stamp_duty: string;
  slippage: string;
  realized_pnl: string;
  realized_pnl_num: number;
  timestamp: number;
  date: string;
}

export interface BacktestResponseDto {
  experiment_id?: number | null;
  metrics: PerformanceMetricsDto;
  equity_curve: EquityChartPointDto[];
  orders: OrderDto[];
  fills: FillDto[];
  monthly_returns: MonthlyReturnDto[];
  strategy_attributions: StrategyAttributionDto[];
  correlation_matrix: CorrelationMatrixDto;
}

export interface GridSweepCellDto {
  x_value: unknown;
  y_value: unknown;
  total_return: string;
  annualized_return: string;
  sharpe_ratio: string;
  calmar_ratio: string;
  max_drawdown: string;
  win_rate: string;
  total_trades: number;
  final_equity: string;
}

export interface GridSweepResultDto {
  param_x_name: string;
  param_y_name: string;
  objective: string;
  total_runs: number;
  cells: GridSweepCellDto[];
  best_cell?: GridSweepCellDto | null;
}

export interface WalkForwardResponseDto {
  split_date: string;
  in_sample: BacktestResponseDto;
  out_of_sample: BacktestResponseDto;
}

export interface RollingFoldSummaryDto {
  fold: number;
  is_start: string;
  is_end: string;
  oos_start: string;
  oos_end: string;
  is_return: string;
  oos_return: string;
  is_sharpe: string;
  oos_sharpe: string;
  oos_max_drawdown: string;
  oos_trades: number;
}

export interface RollingWalkForwardResponseDto {
  num_folds: number;
  folds: RollingFoldSummaryDto[];
  avg_is_return: string;
  avg_oos_return: string;
  avg_oos_sharpe: string;
  worst_oos_drawdown: string;
}

export interface MonteCarloReportDto {
  iterations: number;
  closing_trades: number;
  p05_return: string;
  p50_return: string;
  p95_return: string;
  p95_max_drawdown: string;
  p99_max_drawdown: string;
  prob_of_profit: string;
}

export interface SlippageStressPointDto {
  multiplier: string;
  slippage_bps: string;
  total_return: string;
  sharpe_ratio: string;
  calmar_ratio: string;
  max_drawdown: string;
  total_trades: number;
  final_equity: string;
}

export interface StressTestResponseDto {
  monte_carlo: MonteCarloReportDto;
  slippage_sensitivity: {
    base_slippage_bps: string;
    points: SlippageStressPointDto[];
  };
}

export interface ExperimentRecordDto {
  id: number;
  created_at: string;
  label: string;
  notes: string;
  symbols: string[];
  strategies: string[];
  total_return: string;
  annualized_return: string;
  sharpe_ratio: string;
  calmar_ratio: string;
  max_drawdown: string;
  win_rate: string;
  total_trades: number;
  final_equity: string;
}

export interface PaperSnapshotDto {
  gateway: string;
  updated_at: number;
  account: {
    total_equity: string;
    cash: string;
    available_cash: string;
    margin_used: string;
    unrealized_pnl: string;
    realized_pnl: string;
  };
  positions: Array<{
    strategy_id: string;
    symbol: string;
    side: string;
    quantity: string;
    avg_cost: string;
    unrealized_pnl: string;
  }>;
  orders: OrderDto[];
  fills: Array<{
    fill_id: number;
    symbol: string;
    side: string;
    price: string;
    quantity: string;
    realized_pnl: string;
  }>;
  circuit_breaker_tripped: boolean;
}

export interface WebhookAlertResponseDto {
  delivered: boolean;
  channel: string;
  status_detail: string;
  payload_preview: unknown;
}

export interface SelectedStrategyConfig {
  id: string;
  name: string;
  kind: string;
  source_path?: string | null;
  enabled: boolean;
  paramsText: string;
  paramsError?: string;
}

export interface VisibleDateRange {
  from: string;
  to: string;
}

export interface AlgoSliceDto {
  slice_index: number;
  scheduled_ts: number;
  symbol: string;
  side: string;
  offset: string;
  quantity: string;
  expected_bar_volume: string;
  participation_ratio: string;
  est_impact_bps: string;
}

export interface AlgoExecutionPlanDto {
  algo: 'twap' | 'vwap';
  symbol: string;
  total_requested_qty: string;
  total_planned_qty: string;
  unfilled_remainder: string;
  max_volume_ratio: string;
  est_weighted_impact_bps: string;
  slices: AlgoSliceDto[];
}

export interface CrossSectionalFactorReportDto {
  factor_name: string;
  num_periods: number;
  ic_mean: string;
  ic_std: string;
  ic_ir: string;
  rank_ic_mean: string;
  rank_ic_ir: string;
  long_short_mean_return: string;
  long_short_cumulative_return: string;
  top_bucket_avg_turnover: string;
  quintiles: Array<{
    bucket: number;
    label: string;
    mean_return: string;
    cumulative_return: string;
    avg_count: string;
  }>;
}

export interface PortfolioRebalancePlanDto {
  total_equity: string;
  total_allocated_weight: string;
  cash_buffer_weight: string;
  sector_exposures: Record<string, string>;
  clipped_warnings: string[];
  rows: Array<{
    symbol: string;
    sector: string;
    raw_risk_parity_weight: string;
    capped_target_weight: string;
    current_weight: string;
    target_qty: string;
    current_qty: string;
    delta_qty: string;
    action: string;
  }>;
}

export interface BrokerAdapterInfoDto {
  protocol: string;
  name: string;
  asset_classes: string[];
  default_endpoint: string;
  crash_recovery_enabled: boolean;
  mode: string;
}

export interface ReconciliationReportDto {
  matched_count: number;
  mismatch_count: number;
  is_clean: boolean;
  discrepancies: Array<{
    symbol: string;
    direction: string;
    local_qty: string;
    remote_qty: string;
    delta_qty: string;
    status: string;
  }>;
}

export interface PipelineConfigDto {
  enabled: boolean;
  schedule_hhmm: string;
  symbols: string[];
  strategy_name: string;
  initial_capital: string;
  max_symbol_weight: string;
  max_sector_weight: string;
  webhook_channel: 'feishu' | 'dingtalk' | 'telegram' | 'custom';
  webhook_url: string;
}

export interface PipelineRunRecordDto {
  id: number;
  run_at: string;
  trigger_mode: string;
  status: string;
  symbols_count: number;
  signals_generated: number;
  webhook_delivered: boolean;
  summary_text: string;
}
