import React from 'react';
import type { ColorScheme, PerformanceMetricsDto } from '../types';

interface KpiBarProps {
  metrics: PerformanceMetricsDto | null;
  colorScheme: ColorScheme;
}

export const KpiBar: React.FC<KpiBarProps> = React.memo(({ metrics, colorScheme }) => {
  const upClass = colorScheme === 'cn' ? 'text-rose-400' : 'text-emerald-400';
  const downClass = colorScheme === 'cn' ? 'text-emerald-400' : 'text-rose-400';

  const fmtPct = (v?: string | null) => {
    if (v == null || v === '') return '--';
    const n = Number(v) * 100;
    if (!Number.isFinite(n)) return '--';
    return `${n >= 0 ? '+' : ''}${n.toFixed(2)}%`;
  };

  const fmtNum = (v?: string | null, digits = 2) => {
    if (v == null || v === '') return '--';
    const n = Number(v);
    return Number.isFinite(n) ? n.toFixed(digits) : '--';
  };

  const signColor = (v?: string | null, invert = false) => {
    if (v == null || v === '') return 'text-slate-200';
    const n = Number(v);
    if (!Number.isFinite(n) || n === 0) return 'text-slate-200';
    const positive = invert ? n < 0 : n > 0;
    return positive ? upClass : downClass;
  };

  const cards = [
    {
      label: '总收益率',
      value: fmtPct(metrics?.total_return),
      sub: metrics
        ? `期末 ¥${Number(metrics.final_equity).toLocaleString('en-US', { minimumFractionDigits: 2 })}`
        : '点击左侧运行回测',
      valueClass: signColor(metrics?.total_return),
      accent: 'from-sky-500/40 to-transparent',
    },
    {
      label: '年化收益率',
      value: fmtPct(metrics?.annualized_return),
      sub:
        metrics?.excess_return != null
          ? `超额 ${fmtPct(metrics.excess_return)}`
          : '252 交易日年化',
      valueClass: signColor(metrics?.annualized_return),
      accent: 'from-indigo-500/40 to-transparent',
    },
    {
      label: '夏普 / 卡玛',
      value: metrics ? `${fmtNum(metrics.sharpe_ratio)} / ${fmtNum(metrics.calmar_ratio)}` : '--',
      sub: 'Sharpe / Calmar',
      valueClass: signColor(metrics?.sharpe_ratio),
      accent: 'from-cyan-500/40 to-transparent',
    },
    {
      label: '最大回撤',
      value: metrics ? `-${(Number(metrics.max_drawdown) * 100).toFixed(2)}%` : '--',
      sub: '历史峰谷最大跌幅',
      valueClass: downClass,
      accent: 'from-emerald-500/40 to-transparent',
    },
    {
      label: 'Alpha / Beta',
      value:
        metrics?.alpha != null && metrics?.beta != null
          ? `${fmtPct(metrics.alpha)} / ${fmtNum(metrics.beta)}`
          : '--',
      sub:
        metrics?.information_ratio != null
          ? `IR ${fmtNum(metrics.information_ratio)}`
          : '选择基准后计算',
      valueClass: signColor(metrics?.alpha),
      accent: 'from-violet-500/40 to-transparent',
    },
    {
      label: '平仓胜率 / 盈亏比',
      value: metrics
        ? `${(Number(metrics.win_rate) * 100).toFixed(1)}% / ${fmtNum(metrics.profit_loss_ratio)}`
        : '--',
      sub: metrics ? `平仓 ${metrics.closing_trades} 笔` : '--',
      valueClass: 'text-sky-300',
      accent: 'from-amber-500/40 to-transparent',
    },
    {
      label: '总成交笔数',
      value: metrics ? String(metrics.total_trades) : '--',
      sub: metrics
        ? `佣金 ¥${metrics.total_commission} / 税 ¥${metrics.total_stamp_duty}`
        : '--',
      valueClass: 'text-slate-100',
      accent: 'from-slate-400/30 to-transparent',
    },
  ];

  return (
    <div className="grid grid-cols-2 md:grid-cols-4 xl:grid-cols-7 gap-2.5">
      {cards.map((c) => (
        <div
          key={c.label}
          className="panel-card relative overflow-hidden rounded-xl px-3.5 py-3 flex flex-col justify-between transition duration-200 hover:border-sky-500/40"
        >
          <div className={`absolute inset-x-0 top-0 h-[2px] bg-gradient-to-r ${c.accent}`} />
          <span className="text-[11px] font-medium text-slate-400 tracking-wide">{c.label}</span>
          <span className={`text-lg font-mono font-semibold tabular-nums mt-1.5 ${c.valueClass}`}>
            {c.value}
          </span>
          <span className="text-[10px] font-mono text-slate-500 truncate mt-1">{c.sub}</span>
        </div>
      ))}
    </div>
  );
});
