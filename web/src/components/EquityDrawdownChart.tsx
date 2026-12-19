import React, { useEffect, useRef } from 'react';
import * as echarts from 'echarts';
import type { ColorScheme, EquityChartPointDto, VisibleDateRange } from '../types';

interface EquityDrawdownChartProps {
  equityCurve: EquityChartPointDto[];
  colorScheme: ColorScheme;
  syncedRange: VisibleDateRange | null;
}

export const EquityDrawdownChart: React.FC<EquityDrawdownChartProps> = React.memo(({
  equityCurve,
  colorScheme,
  syncedRange,
}) => {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const instanceRef = useRef<echarts.ECharts | null>(null);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const chart = echarts.init(el, undefined, { renderer: 'canvas' });
    instanceRef.current = chart;

    const resizeObserver = new ResizeObserver(() => {
      chart.resize();
    });
    resizeObserver.observe(el);

    return () => {
      resizeObserver.disconnect();
      chart.dispose();
      instanceRef.current = null;
    };
  }, []);

  useEffect(() => {
    const chart = instanceRef.current;
    if (!chart) return;

    const dates = equityCurve.map((p) => p.date);
    const equities = equityCurve.map((p) => p.equity);
    const drawdowns = equityCurve.map((p) => p.drawdown_pct);
    const ddColor = colorScheme === 'cn' ? '#22c55e' : '#ef4444';

    chart.setOption({
      backgroundColor: '#111622',
      animation: false,
      tooltip: {
        trigger: 'axis',
        axisPointer: { type: 'cross', link: [{ xAxisIndex: 'all' }] },
        backgroundColor: '#0b0e14',
        borderColor: '#253149',
        textStyle: {
          color: '#e2e8f0',
          fontFamily: '"JetBrains Mono", monospace',
          fontSize: 11,
        },
      },
      axisPointer: {
        link: [{ xAxisIndex: 'all' }],
      },
      grid: [
        { left: 68, right: 20, top: 24, height: '48%' },
        { left: 68, right: 20, top: '66%', height: '22%' },
      ],
      xAxis: [
        {
          type: 'category',
          data: dates,
          boundaryGap: false,
          axisLine: { lineStyle: { color: '#1f293d' } },
          axisLabel: { show: false },
          gridIndex: 0,
        },
        {
          type: 'category',
          data: dates,
          boundaryGap: false,
          axisLine: { lineStyle: { color: '#1f293d' } },
          axisLabel: { color: '#94a3b8', fontSize: 10, fontFamily: 'monospace' },
          gridIndex: 1,
        },
      ],
      yAxis: [
        {
          type: 'value',
          scale: true,
          gridIndex: 0,
          splitLine: { lineStyle: { color: '#1a2234' } },
          axisLabel: {
            color: '#94a3b8',
            fontSize: 10,
            fontFamily: 'monospace',
            formatter: (v: number) => `${(v / 10000).toFixed(1)}w`,
          },
        },
        {
          type: 'value',
          max: 0,
          gridIndex: 1,
          splitLine: { lineStyle: { color: '#1a2234' } },
          axisLabel: {
            color: '#94a3b8',
            fontSize: 10,
            fontFamily: 'monospace',
            formatter: (v: number) => `${v.toFixed(1)}%`,
          },
        },
      ],
      dataZoom: [
        {
          type: 'inside',
          xAxisIndex: [0, 1],
        },
      ],
      series: [
        {
          name: '账户净值',
          type: 'line',
          xAxisIndex: 0,
          yAxisIndex: 0,
          data: equities,
          showSymbol: false,
          lineStyle: { color: '#38bdf8', width: 2 },
          areaStyle: {
            color: new echarts.graphic.LinearGradient(0, 0, 0, 1, [
              { offset: 0, color: 'rgba(56, 189, 248, 0.25)' },
              { offset: 1, color: 'rgba(56, 189, 248, 0.01)' },
            ]),
          },
        },
        {
          name: '水下回撤 (%)',
          type: 'line',
          xAxisIndex: 1,
          yAxisIndex: 1,
          data: drawdowns,
          showSymbol: false,
          lineStyle: { color: ddColor, width: 1.5 },
          areaStyle: {
            color: `${ddColor}33`,
          },
        },
      ],
    });
  }, [equityCurve, colorScheme]);

  // Sync ECharts dataZoom window when Lightweight Charts visible range changes.
  useEffect(() => {
    const chart = instanceRef.current;
    if (!chart || !syncedRange || equityCurve.length === 0) return;

    const dates = equityCurve.map((p) => p.date);
    let startIdx = dates.findIndex((d) => d >= syncedRange.from);
    if (startIdx < 0) startIdx = 0;
    let endIdx = dates.length - 1;
    for (let i = dates.length - 1; i >= 0; i--) {
      if (dates[i] <= syncedRange.to) {
        endIdx = i;
        break;
      }
    }
    if (endIdx < startIdx) endIdx = startIdx;

    chart.dispatchAction({
      type: 'dataZoom',
      startValue: startIdx,
      endValue: endIdx,
    });
  }, [syncedRange, equityCurve]);

  return (
    <div className="panel-card rounded-xl overflow-hidden">
      <div className="px-3.5 py-2 border-b border-[#1f293d] flex items-center justify-between text-xs">
        <span className="font-semibold text-slate-200">策略净值曲线 & 动态水下回撤</span>
        <span className="font-mono text-[11px] text-slate-400">
          {equityCurve.length} 个交易日
        </span>
      </div>
      <div ref={containerRef} className="w-full h-[270px]" />
    </div>
  );
});
