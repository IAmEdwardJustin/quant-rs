import React, { useEffect, useState } from 'react';
import { Layers, ShieldCheck, Play, RefreshCw, Loader2, CheckCircle2, AlertTriangle } from 'lucide-react';
import {
  computePortfolioRebalanceApi,
  evaluateFactorApi,
  fetchLiveAdaptersApi,
  fetchPipelineConfigApi,
  fetchPipelineHistoryApi,
  planExecutionAlgoApi,
  reconcileLivePositionsApi,
  triggerPipelineRunApi,
  updatePipelineConfigApi,
} from '../api';
import type {
  AlgoExecutionPlanDto,
  BrokerAdapterInfoDto,
  CrossSectionalFactorReportDto,
  InstrumentDto,
  PipelineConfigDto,
  PipelineRunRecordDto,
  PortfolioRebalancePlanDto,
  ReconciliationReportDto,
} from '../types';

interface ProQuantSuitePanelProps {
  mode: 'pro_research' | 'live_pipeline';
  instruments: InstrumentDto[];
}

export const ProQuantSuitePanel: React.FC<ProQuantSuitePanelProps> = ({ mode, instruments }) => {
  const defaultSym = instruments[0]?.symbol || '600519.SH';

  // 1. Algo Execution Planner (TWAP/VWAP)
  const [algoSymbol, setAlgoSymbol] = useState(defaultSym);
  const [algoType, setAlgoType] = useState<'twap' | 'vwap'>('vwap');
  const [algoQty, setAlgoQty] = useState('10000');
  const [algoCap, setAlgoCap] = useState('0.10');
  const [algoPlan, setAlgoPlan] = useState<AlgoExecutionPlanDto | null>(null);
  const [algoLoading, setAlgoLoading] = useState(false);

  // 2. Cross-Sectional Factor Evaluation
  const [factorLookback, setFactorLookback] = useState(10);
  const [factorForward, setFactorForward] = useState(5);
  const [factorReport, setFactorReport] = useState<CrossSectionalFactorReportDto | null>(null);
  const [factorLoading, setFactorLoading] = useState(false);

  // 3. Portfolio Risk Parity Rebalancer
  const [rebalEquity, setRebalEquity] = useState('1000000');
  const [maxSymW, setMaxSymW] = useState('0.35');
  const [maxSecW, setMaxSecW] = useState('0.50');
  const [rebalPlan, setRebalPlan] = useState<PortfolioRebalancePlanDto | null>(null);
  const [rebalLoading, setRebalLoading] = useState(false);

  // 4. Live Broker Adapters & Reconciliation
  const [adapters, setAdapters] = useState<BrokerAdapterInfoDto[]>([]);
  const [remoteSym, setRemoteSym] = useState(defaultSym);
  const [remoteQty, setRemoteQty] = useState('200');
  const [reconcileRes, setReconcileRes] = useState<ReconciliationReportDto | null>(null);
  const [reconcileLoading, setReconcileLoading] = useState(false);

  // 5. Post-Close Automated Signal Pipeline
  const [pipeCfg, setPipeCfg] = useState<PipelineConfigDto | null>(null);
  const [pipeRuns, setPipeRuns] = useState<PipelineRunRecordDto[]>([]);
  const [pipeBusy, setPipeBusy] = useState(false);
  const [pipeMsg, setPipeMsg] = useState<string | null>(null);

  useEffect(() => {
    if (mode === 'live_pipeline') {
      fetchLiveAdaptersApi().then(setAdapters).catch(() => {});
      fetchPipelineConfigApi().then(setPipeCfg).catch(() => {});
      fetchPipelineHistoryApi().then(setPipeRuns).catch(() => {});
    }
  }, [mode]);

  const handlePlanAlgo = async () => {
    setAlgoLoading(true);
    try {
      const res = await planExecutionAlgoApi({
        symbol: algoSymbol,
        algo: algoType,
        side: 'buy',
        total_quantity: algoQty,
        num_slices: 6,
        max_volume_ratio: algoCap,
      });
      setAlgoPlan(res);
    } finally {
      setAlgoLoading(false);
    }
  };

  const handleEvalFactor = async () => {
    setFactorLoading(true);
    try {
      const res = await evaluateFactorApi({
        factor_name: `momentum_${factorLookback}d_fwd_${factorForward}d`,
        lookback_days: factorLookback,
        forward_days: factorForward,
        num_buckets: 4,
      });
      setFactorReport(res);
    } finally {
      setFactorLoading(false);
    }
  };

  const handleRebalance = async () => {
    setRebalLoading(true);
    try {
      const res = await computePortfolioRebalanceApi({
        total_equity: rebalEquity,
        max_symbol_weight: maxSymW,
        max_sector_weight: maxSecW,
        target_gross_exposure: '0.95',
      });
      setRebalPlan(res);
    } finally {
      setRebalLoading(false);
    }
  };

  const handleReconcile = async () => {
    setReconcileLoading(true);
    try {
      const res = await reconcileLivePositionsApi([
        { symbol: remoteSym, direction: 'long', quantity: remoteQty, avg_price: '100' },
      ]);
      setReconcileRes(res);
    } finally {
      setReconcileLoading(false);
    }
  };

  const handleSavePipeline = async () => {
    if (!pipeCfg) return;
    setPipeBusy(true);
    setPipeMsg(null);
    try {
      const saved = await updatePipelineConfigApi(pipeCfg);
      setPipeCfg(saved);
      setPipeMsg(`已保存定时配置 (${saved.enabled ? `每日 ${saved.schedule_hhmm} 自动执行` : '已暂停自动触发'})`);
    } finally {
      setPipeBusy(false);
    }
  };

  const handleRunPipelineNow = async () => {
    setPipeBusy(true);
    setPipeMsg(null);
    try {
      const rec = await triggerPipelineRunApi();
      setPipeMsg(`执行完成 #${rec.id}：生成 ${rec.signals_generated} 笔调仓信号`);
      const hist = await fetchPipelineHistoryApi();
      setPipeRuns(hist);
    } finally {
      setPipeBusy(false);
    }
  };

  if (mode === 'pro_research') {
    return (
      <div className="grid grid-cols-1 xl:grid-cols-3 gap-3 text-xs">
        {/* Card 1: TWAP / VWAP Execution Planner */}
        <div className="bg-slate-900/70 border border-slate-800 rounded-lg p-3 space-y-2.5">
          <div className="flex items-center justify-between">
            <span className="font-semibold text-slate-200 flex items-center gap-1.5">
              <Layers className="w-3.5 h-3.5 text-cyan-400" />
              TWAP / VWAP 流动性拆单
            </span>
            <button
              onClick={handlePlanAlgo}
              disabled={algoLoading}
              className="px-2.5 py-1 rounded bg-cyan-600 hover:bg-cyan-500 text-white font-medium flex items-center gap-1 disabled:opacity-50"
            >
              {algoLoading ? <Loader2 className="w-3 h-3 animate-spin" /> : <Play className="w-3 h-3" />}
              生成拆单
            </button>
          </div>
          <div className="grid grid-cols-2 gap-2">
            <select
              value={algoSymbol}
              onChange={(e) => setAlgoSymbol(e.target.value)}
              className="bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
            >
              {instruments.map((i) => (
                <option key={i.symbol} value={i.symbol}>{i.symbol}</option>
              ))}
            </select>
            <select
              value={algoType}
              onChange={(e) => setAlgoType(e.target.value as 'twap' | 'vwap')}
              className="bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
            >
              <option value="vwap">VWAP (按量加权)</option>
              <option value="twap">TWAP (均匀拆单)</option>
            </select>
            <input
              value={algoQty}
              onChange={(e) => setAlgoQty(e.target.value)}
              placeholder="总数量"
              className="bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
            />
            <input
              value={algoCap}
              onChange={(e) => setAlgoCap(e.target.value)}
              placeholder="参与率上限 (0.10)"
              className="bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
            />
          </div>
          {algoPlan && (
            <div className="space-y-1.5 pt-1 border-t border-slate-800">
              <div className="flex justify-between text-slate-300">
                <span>计划成交: <b>{algoPlan.total_planned_qty}</b> / 剩余: {algoPlan.unfilled_remainder}</span>
                <span className="text-amber-300">预估冲击: {algoPlan.est_weighted_impact_bps} bps</span>
              </div>
              <div className="max-h-36 overflow-y-auto space-y-1">
                {algoPlan.slices.map((s) => (
                  <div key={s.slice_index} className="flex justify-between bg-slate-950/60 px-2 py-1 rounded text-[11px]">
                    <span className="text-slate-400">#{s.slice_index}</span>
                    <span className="text-slate-200">{s.quantity} 股/手</span>
                    <span className="text-cyan-300">参与 {(Number(s.participation_ratio) * 100).toFixed(1)}%</span>
                    <span className="text-amber-300">{s.est_impact_bps}bp</span>
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>

        {/* Card 2: Cross-Sectional Factor Engine */}
        <div className="bg-slate-900/70 border border-slate-800 rounded-lg p-3 space-y-2.5">
          <div className="flex items-center justify-between">
            <span className="font-semibold text-slate-200">横截面多因子检验 (IC / 分层)</span>
            <button
              onClick={handleEvalFactor}
              disabled={factorLoading}
              className="px-2.5 py-1 rounded bg-indigo-600 hover:bg-indigo-500 text-white font-medium flex items-center gap-1 disabled:opacity-50"
            >
              {factorLoading ? <Loader2 className="w-3 h-3 animate-spin" /> : <Play className="w-3 h-3" />}
              检验动量因子
            </button>
          </div>
          <div className="grid grid-cols-2 gap-2">
            <label className="text-[11px] text-slate-400">
              回看窗口 (日)
              <input
                type="number"
                value={factorLookback}
                onChange={(e) => setFactorLookback(Number(e.target.value) || 10)}
                className="mt-0.5 w-full bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
              />
            </label>
            <label className="text-[11px] text-slate-400">
              持有前瞻 (日)
              <input
                type="number"
                value={factorForward}
                onChange={(e) => setFactorForward(Number(e.target.value) || 5)}
                className="mt-0.5 w-full bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
              />
            </label>
          </div>
          {factorReport && (
            <div className="space-y-1.5 pt-1 border-t border-slate-800">
              <div className="grid grid-cols-3 gap-1.5 text-[11px]">
                <div className="bg-slate-950/70 p-1.5 rounded">
                  <div className="text-slate-400">IC 均值 / IR</div>
                  <div className="font-semibold text-cyan-300">{factorReport.ic_mean} / {factorReport.ic_ir}</div>
                </div>
                <div className="bg-slate-950/70 p-1.5 rounded">
                  <div className="text-slate-400">RankIC</div>
                  <div className="font-semibold text-emerald-300">{factorReport.rank_ic_mean}</div>
                </div>
                <div className="bg-slate-950/70 p-1.5 rounded">
                  <div className="text-slate-400">多空累计</div>
                  <div className="font-semibold text-amber-300">
                    {(Number(factorReport.long_short_cumulative_return) * 100).toFixed(2)}%
                  </div>
                </div>
              </div>
              <div className="space-y-1">
                {factorReport.quintiles.map((q) => (
                  <div key={q.bucket} className="flex justify-between bg-slate-950/50 px-2 py-1 rounded text-[11px]">
                    <span className="font-medium text-slate-300">{q.label}</span>
                    <span className="text-slate-400">期均 {(Number(q.mean_return) * 100).toFixed(2)}%</span>
                    <span className={Number(q.cumulative_return) >= 0 ? 'text-emerald-400' : 'text-rose-400'}>
                      累计 {(Number(q.cumulative_return) * 100).toFixed(2)}%
                    </span>
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>

        {/* Card 3: Portfolio Risk Parity & Sector Exposure Guard */}
        <div className="bg-slate-900/70 border border-slate-800 rounded-lg p-3 space-y-2.5">
          <div className="flex items-center justify-between">
            <span className="font-semibold text-slate-200">风险平价与行业敞口再平衡</span>
            <button
              onClick={handleRebalance}
              disabled={rebalLoading}
              className="px-2.5 py-1 rounded bg-emerald-600 hover:bg-emerald-500 text-white font-medium flex items-center gap-1 disabled:opacity-50"
            >
              {rebalLoading ? <Loader2 className="w-3 h-3 animate-spin" /> : <Play className="w-3 h-3" />}
              生成调仓单
            </button>
          </div>
          <div className="grid grid-cols-3 gap-1.5">
            <input
              value={rebalEquity}
              onChange={(e) => setRebalEquity(e.target.value)}
              placeholder="总资金"
              className="bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
            />
            <input
              value={maxSymW}
              onChange={(e) => setMaxSymW(e.target.value)}
              placeholder="单标的上限"
              className="bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
            />
            <input
              value={maxSecW}
              onChange={(e) => setMaxSecW(e.target.value)}
              placeholder="行业上限"
              className="bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
            />
          </div>
          {rebalPlan && (
            <div className="space-y-1.5 pt-1 border-t border-slate-800">
              {rebalPlan.clipped_warnings.length > 0 && (
                <div className="text-[11px] text-amber-300 bg-amber-950/40 border border-amber-800/60 rounded p-1.5">
                  {rebalPlan.clipped_warnings[0]}
                </div>
              )}
              <div className="max-h-36 overflow-y-auto space-y-1">
                {rebalPlan.rows.map((r) => (
                  <div key={r.symbol} className="flex justify-between bg-slate-950/60 px-2 py-1 rounded text-[11px]">
                    <span className="text-slate-200">{r.symbol}</span>
                    <span className="text-slate-400">{r.sector}</span>
                    <span className="text-cyan-300">{(Number(r.capped_target_weight) * 100).toFixed(1)}%</span>
                    <span className={r.action === 'BUY' ? 'text-emerald-400' : r.action === 'SELL' ? 'text-rose-400' : 'text-slate-400'}>
                      {r.action} {Math.abs(Number(r.delta_qty))}
                    </span>
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>
      </div>
    );
  }

  // mode === 'live_pipeline'
  return (
    <div className="grid grid-cols-1 xl:grid-cols-2 gap-3 text-xs">
      {/* Card 4: Live Broker Adapters & Crash Recovery Reconciliation */}
      <div className="bg-slate-900/70 border border-slate-800 rounded-lg p-3 space-y-2.5">
        <div className="flex items-center justify-between">
          <span className="font-semibold text-slate-200 flex items-center gap-1.5">
            <ShieldCheck className="w-3.5 h-3.5 text-emerald-400" />
            实盘协议桥接 (QMT / CTP / IBKR / WS) & 持仓对账
          </span>
        </div>
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-1.5">
          {adapters.map((a) => (
            <div key={a.protocol} className="bg-slate-950/70 border border-slate-800 rounded p-2">
              <div className="font-medium text-slate-200">{a.name}</div>
              <div className="text-[11px] text-slate-400 truncate">{a.default_endpoint}</div>
              <div className="text-[10px] text-emerald-400 mt-0.5">{a.mode} · SQLite 断线恢复</div>
            </div>
          ))}
        </div>
        <div className="pt-2 border-t border-slate-800 space-y-2">
          <div className="text-[11px] text-slate-400">模拟柜台回报持仓进行启动/断线对账检验：</div>
          <div className="flex gap-2">
            <input
              value={remoteSym}
              onChange={(e) => setRemoteSym(e.target.value)}
              className="flex-1 bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
              placeholder="柜台持仓标的"
            />
            <input
              value={remoteQty}
              onChange={(e) => setRemoteQty(e.target.value)}
              className="w-24 bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
              placeholder="柜台数量"
            />
            <button
              onClick={handleReconcile}
              disabled={reconcileLoading}
              className="px-3 py-1 rounded bg-amber-600 hover:bg-amber-500 text-white font-medium disabled:opacity-50"
            >
              {reconcileLoading ? '对账中...' : '执行对账'}
            </button>
          </div>
          {reconcileRes && (
            <div className="bg-slate-950/80 border border-slate-800 rounded p-2 space-y-1">
              <div className="flex items-center gap-1.5 font-medium">
                {reconcileRes.is_clean ? (
                  <span className="text-emerald-400 flex items-center gap-1">
                    <CheckCircle2 className="w-3.5 h-3.5" /> 持仓完全一致 (匹配 {reconcileRes.matched_count} 项)
                  </span>
                ) : (
                  <span className="text-amber-300 flex items-center gap-1">
                    <AlertTriangle className="w-3.5 h-3.5" /> 发现 {reconcileRes.mismatch_count} 项持仓差异
                  </span>
                )}
              </div>
              {reconcileRes.discrepancies.map((d, idx) => (
                <div key={idx} className="text-[11px] text-slate-300 flex justify-between">
                  <span>{d.symbol} ({d.direction})</span>
                  <span>本地 {d.local_qty} vs 柜台 {d.remote_qty}</span>
                  <span className="text-rose-400">{d.status}</span>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>

      {/* Card 5: Post-Close Automated Signal Pipeline */}
      <div className="bg-slate-900/70 border border-slate-800 rounded-lg p-3 space-y-2.5">
        <div className="flex items-center justify-between">
          <span className="font-semibold text-slate-200 flex items-center gap-1.5">
            <RefreshCw className="w-3.5 h-3.5 text-cyan-400" />
            收盘后自动化信号流水线 (定时调仓 + Webhook)
          </span>
          <div className="flex gap-1.5">
            <button
              onClick={handleSavePipeline}
              disabled={pipeBusy || !pipeCfg}
              className="px-2.5 py-1 rounded bg-slate-700 hover:bg-slate-600 text-slate-100 disabled:opacity-50"
            >
              保存配置
            </button>
            <button
              onClick={handleRunPipelineNow}
              disabled={pipeBusy}
              className="px-2.5 py-1 rounded bg-cyan-600 hover:bg-cyan-500 text-white font-medium flex items-center gap-1 disabled:opacity-50"
            >
              {pipeBusy ? <Loader2 className="w-3 h-3 animate-spin" /> : <Play className="w-3 h-3" />}
              立即执行
            </button>
          </div>
        </div>

        {pipeCfg && (
          <div className="grid grid-cols-2 gap-2">
            <label className="flex items-center gap-2 text-slate-300 col-span-2">
              <input
                type="checkbox"
                checked={pipeCfg.enabled}
                onChange={(e) => setPipeCfg({ ...pipeCfg, enabled: e.target.checked })}
              />
              启用每日收盘定时调度（后端 Tokio 守护任务自动触发）
            </label>
            <input
              value={pipeCfg.schedule_hhmm}
              onChange={(e) => setPipeCfg({ ...pipeCfg, schedule_hhmm: e.target.value })}
              placeholder="触发时间 HH:MM (如 15:30)"
              className="bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
            />
            <select
              value={pipeCfg.webhook_channel}
              onChange={(e) =>
                setPipeCfg({
                  ...pipeCfg,
                  webhook_channel: e.target.value as PipelineConfigDto['webhook_channel'],
                })
              }
              className="bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
            >
              <option value="feishu">飞书 Webhook</option>
              <option value="dingtalk">钉钉 Webhook</option>
              <option value="telegram">Telegram Bot</option>
              <option value="custom">自定义 JSON</option>
            </select>
            <input
              value={pipeCfg.webhook_url}
              onChange={(e) => setPipeCfg({ ...pipeCfg, webhook_url: e.target.value })}
              placeholder="Webhook URL (或 dry-run://post-close)"
              className="col-span-2 bg-slate-950 border border-slate-700 rounded px-2 py-1 text-slate-200"
            />
          </div>
        )}

        {pipeMsg && <div className="text-[11px] text-emerald-400">{pipeMsg}</div>}

        <div className="pt-1 border-t border-slate-800 space-y-1 max-h-36 overflow-y-auto">
          {pipeRuns.length === 0 ? (
            <div className="text-[11px] text-slate-500">暂无流水线执行记录，点击「立即执行」生成次日调仓清单。</div>
          ) : (
            pipeRuns.map((r) => (
              <div key={r.id} className="bg-slate-950/70 rounded p-2 text-[11px] space-y-0.5">
                <div className="flex justify-between text-slate-300">
                  <span>#{r.id} [{r.trigger_mode}] · {r.signals_generated} 笔调仓单</span>
                  <span className="text-slate-500">{r.run_at.slice(0, 19).replace('T', ' ')}</span>
                </div>
                <pre className="text-[10px] text-slate-400 whitespace-pre-wrap font-mono">{r.summary_text}</pre>
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
};
