import type {
  BacktestResponseDto,
  ChartBarDto,
  ExperimentRecordDto,
  GridSweepResultDto,
  InstrumentDto,
  PaperSnapshotDto,
  RollingWalkForwardResponseDto,
  StrategyMetaDto,
  StressTestResponseDto,
  WalkForwardResponseDto,
  WebhookAlertResponseDto,
} from './types';

const API_BASE = import.meta.env.VITE_API_BASE || '';

async function requestJson<T>(url: string, options?: RequestInit): Promise<T> {
  const resp = await fetch(`${API_BASE}${url}`, {
    headers: { 'Content-Type': 'application/json' },
    ...options,
  });
  const rawText = await resp.text();
  let data: any = null;
  try {
    data = rawText ? JSON.parse(rawText) : {};
  } catch {
    if (!resp.ok) throw new Error(rawText || `HTTP ${resp.status}`);
    throw new Error(`响应解析失败: ${rawText.slice(0, 120)}`);
  }
  if (!resp.ok) {
    throw new Error(data?.error || `HTTP ${resp.status}`);
  }
  return data as T;
}

export async function fetchInstruments(): Promise<InstrumentDto[]> {
  const res = await requestJson<{ instruments: InstrumentDto[] }>('/api/instruments');
  return res.instruments;
}

export async function fetchStrategies(): Promise<StrategyMetaDto[]> {
  const res = await requestJson<{ strategies: StrategyMetaDto[] }>('/api/strategies');
  return res.strategies;
}

export async function uploadPythonStrategy(
  filename: string,
  code: string
): Promise<StrategyMetaDto[]> {
  const res = await requestJson<{ strategies: StrategyMetaDto[] }>('/api/strategies/upload', {
    method: 'POST',
    body: JSON.stringify({ filename, code }),
  });
  return res.strategies;
}

export interface UploadMarketPayload {
  symbol: string;
  name: string;
  exchange: string;
  asset_type: 'stock' | 'future';
  t_plus_n?: number;
  lot_size?: string;
  multiplier?: string;
  margin_rate?: string;
  price_tick?: string;
  price_limit_pct?: string;
  csv_content: string;
}

export async function uploadMarketCsv(
  payload: UploadMarketPayload
): Promise<{ imported_symbol: string; bars_count: number; instruments: InstrumentDto[] }> {
  return requestJson('/api/market/upload', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export async function fetchMarketBars(symbol: string, timeframe = '1d'): Promise<ChartBarDto[]> {
  const res = await requestJson<{ bars: ChartBarDto[] }>(
    `/api/market/bars?symbol=${encodeURIComponent(symbol)}&timeframe=${encodeURIComponent(timeframe)}`
  );
  return res.bars;
}

export interface RunBacktestPayload {
  symbols: string[];
  initial_capital: string;
  slippage_bps: string;
  stock_commission_rate: string;
  stock_stamp_duty_rate: string;
  future_commission_rate: string;
  future_close_today_rate: string;
  max_position_pct?: string;
  max_drawdown_halt_pct?: string;
  maintenance_margin_ratio?: string;
  start_date?: string;
  end_date?: string;
  benchmark_symbol?: string;
  sizing_mode?: string;
  sizing_value?: string;
  experiment_label?: string;
  experiment_notes?: string;
  latency_ms: number;
  strategies: Array<{
    id: string;
    kind: string;
    name: string;
    source_path?: string | null;
    params: Record<string, unknown>;
  }>;
}

export async function runBacktestApi(payload: RunBacktestPayload): Promise<BacktestResponseDto> {
  return requestJson<BacktestResponseDto>('/api/backtest/run', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export interface GridSweepPayload extends RunBacktestPayload {
  strategy_id: string;
  param_x_name: string;
  param_x_values: unknown[];
  param_y_name: string;
  param_y_values: unknown[];
  objective: 'sharpe' | 'total_return' | 'calmar';
}

export async function runBacktestSweepApi(payload: GridSweepPayload): Promise<GridSweepResultDto> {
  return requestJson<GridSweepResultDto>('/api/backtest/sweep', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export interface WalkForwardPayload extends RunBacktestPayload {
  split_date: string;
}

export async function runWalkForwardApi(
  payload: WalkForwardPayload
): Promise<WalkForwardResponseDto> {
  return requestJson<WalkForwardResponseDto>('/api/backtest/walk-forward', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export async function runRollingWalkForwardApi(
  payload: RunBacktestPayload & { num_folds: number }
): Promise<RollingWalkForwardResponseDto> {
  return requestJson<RollingWalkForwardResponseDto>('/api/backtest/rolling-walk-forward', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export async function runStressTestApi(
  payload: RunBacktestPayload & { iterations: number }
): Promise<StressTestResponseDto> {
  return requestJson<StressTestResponseDto>('/api/backtest/stress-test', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export async function fetchExperimentsApi(): Promise<ExperimentRecordDto[]> {
  const res = await requestJson<{ experiments: ExperimentRecordDto[] }>('/api/experiments');
  return res.experiments;
}

export async function deleteExperimentApi(id: number): Promise<void> {
  await requestJson(`/api/experiments/${id}`, { method: 'DELETE' });
}

export async function fetchPaperStatusApi(): Promise<PaperSnapshotDto> {
  return requestJson<PaperSnapshotDto>('/api/paper/status');
}

export async function submitPaperOrderApi(payload: {
  symbol: string;
  side: 'buy' | 'sell';
  offset?: string;
  order_type?: 'limit' | 'market';
  price?: string;
  quantity: string;
}): Promise<{ snapshot: PaperSnapshotDto }> {
  return requestJson('/api/paper/order', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export async function injectPaperQuoteApi(payload: {
  symbol: string;
  open: string;
  high: string;
  low: string;
  close: string;
  volume?: string;
}): Promise<{ snapshot: PaperSnapshotDto }> {
  return requestJson('/api/paper/quote', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export async function resetPaperApi(initial_capital?: string): Promise<{ snapshot: PaperSnapshotDto }> {
  return requestJson('/api/paper/reset', {
    method: 'POST',
    body: JSON.stringify({ initial_capital }),
  });
}

export async function testWebhookAlertApi(payload: {
  channel: 'feishu' | 'dingtalk' | 'telegram' | 'custom';
  webhook_url: string;
  title: string;
  message: string;
}): Promise<WebhookAlertResponseDto> {
  return requestJson<WebhookAlertResponseDto>('/api/alerts/test', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

import type {
  AlgoExecutionPlanDto,
  BrokerAdapterInfoDto,
  CrossSectionalFactorReportDto,
  PipelineConfigDto,
  PipelineRunRecordDto,
  PortfolioRebalancePlanDto,
  ReconciliationReportDto,
} from './types';

export async function planExecutionAlgoApi(payload: {
  symbol: string;
  algo: 'twap' | 'vwap';
  side: 'buy' | 'sell';
  total_quantity: string;
  num_slices?: number;
  max_volume_ratio?: string;
}): Promise<AlgoExecutionPlanDto> {
  return requestJson<AlgoExecutionPlanDto>('/api/execution/plan', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export async function evaluateFactorApi(payload: {
  factor_name?: string;
  lookback_days?: number;
  forward_days?: number;
  num_buckets?: number;
}): Promise<CrossSectionalFactorReportDto> {
  return requestJson<CrossSectionalFactorReportDto>('/api/analytics/factors', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export async function computePortfolioRebalanceApi(payload: {
  total_equity: string;
  symbols?: string[];
  max_symbol_weight?: string;
  max_sector_weight?: string;
  target_gross_exposure?: string;
}): Promise<PortfolioRebalancePlanDto> {
  return requestJson<PortfolioRebalancePlanDto>('/api/portfolio/rebalance', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export async function fetchLiveAdaptersApi(): Promise<BrokerAdapterInfoDto[]> {
  const res = await requestJson<{ adapters: BrokerAdapterInfoDto[] }>('/api/live/adapters');
  return res.adapters;
}

export async function reconcileLivePositionsApi(
  remote_positions: Array<{
    symbol: string;
    direction: string;
    quantity: string;
    avg_price: string;
  }>
): Promise<ReconciliationReportDto> {
  return requestJson<ReconciliationReportDto>('/api/live/reconcile', {
    method: 'POST',
    body: JSON.stringify({ remote_positions }),
  });
}

export async function fetchPipelineConfigApi(): Promise<PipelineConfigDto> {
  return requestJson<PipelineConfigDto>('/api/pipeline/config');
}

export async function updatePipelineConfigApi(cfg: PipelineConfigDto): Promise<PipelineConfigDto> {
  return requestJson<PipelineConfigDto>('/api/pipeline/config', {
    method: 'POST',
    body: JSON.stringify(cfg),
  });
}

export async function triggerPipelineRunApi(): Promise<PipelineRunRecordDto> {
  return requestJson<PipelineRunRecordDto>('/api/pipeline/run', { method: 'POST' });
}

export async function fetchPipelineHistoryApi(): Promise<PipelineRunRecordDto[]> {
  const res = await requestJson<{ runs: PipelineRunRecordDto[] }>('/api/pipeline/history');
  return res.runs;
}
