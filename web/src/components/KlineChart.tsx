import React, { useEffect, useRef, useState } from 'react';
import {
  createChart,
  ColorType,
  CrosshairMode,
  type IChartApi,
  type SeriesMarker,
  type Time,
} from 'lightweight-charts';
import type { ChartBarDto, ColorScheme, FillDto, VisibleDateRange } from '../types';

interface KlineChartProps {
  symbol: string;
  timeframe: string;
  onTimeframeChange: (tf: string) => void;
  bars: ChartBarDto[];
  fills: FillDto[];
  colorScheme: ColorScheme;
  onVisibleRangeChange?: (range: VisibleDateRange | null) => void;
}

export const KlineChart: React.FC<KlineChartProps> = React.memo(({
  symbol,
  timeframe,
  onTimeframeChange,
  bars,
  fills,
  colorScheme,
  onVisibleRangeChange,
}) => {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const chartRef = useRef<IChartApi | null>(null);
  const [showBoll, setShowBoll] = useState(true);
  const rangeCbRef = useRef(onVisibleRangeChange);
  rangeCbRef.current = onVisibleRangeChange;

  const lastRsi = bars.length > 0 ? bars[bars.length - 1].rsi14 : null;

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const upColor = colorScheme === 'cn' ? '#ef4444' : '#22c55e';
    const downColor = colorScheme === 'cn' ? '#22c55e' : '#ef4444';

    const chart = createChart(el, {
      layout: {
        background: { type: ColorType.Solid, color: '#111622' },
        textColor: '#94a3b8',
        fontFamily: '"JetBrains Mono", ui-monospace, monospace',
        fontSize: 11,
      },
      grid: {
        vertLines: { color: '#1a2234' },
        horzLines: { color: '#1a2234' },
      },
      crosshair: {
        mode: CrosshairMode.Normal,
      },
      rightPriceScale: {
        borderColor: '#1f293d',
      },
      timeScale: {
        borderColor: '#1f293d',
        timeVisible: false,
      },
      width: el.clientWidth,
      height: 360,
    });
    chartRef.current = chart;

    const candleSeries = chart.addCandlestickSeries({
      upColor,
      downColor,
      borderUpColor: upColor,
      borderDownColor: downColor,
      wickUpColor: upColor,
      wickDownColor: downColor,
    });

    const volumeSeries = chart.addHistogramSeries({
      priceFormat: { type: 'volume' },
      priceScaleId: '',
    });
    volumeSeries.priceScale().applyOptions({
      scaleMargins: { top: 0.8, bottom: 0 },
    });

    const ma5Series = chart.addLineSeries({
      color: '#f59e0b',
      lineWidth: 1,
      title: 'MA5',
      priceLineVisible: false,
    });

    const ma20Series = chart.addLineSeries({
      color: '#38bdf8',
      lineWidth: 1,
      title: 'MA20',
      priceLineVisible: false,
    });

    const bollUpperSeries = showBoll
      ? chart.addLineSeries({
          color: '#a78bfa99',
          lineWidth: 1,
          lineStyle: 2,
          title: 'BOLL+',
          priceLineVisible: false,
        })
      : null;

    const bollLowerSeries = showBoll
      ? chart.addLineSeries({
          color: '#a78bfa99',
          lineWidth: 1,
          lineStyle: 2,
          title: 'BOLL-',
          priceLineVisible: false,
        })
      : null;

    if (bars.length > 0) {
      candleSeries.setData(
        bars.map((b) => ({
          time: b.time as Time,
          open: b.open,
          high: b.high,
          low: b.low,
          close: b.close,
        }))
      );

      volumeSeries.setData(
        bars.map((b) => ({
          time: b.time as Time,
          value: b.volume,
          color: b.close >= b.open ? `${upColor}55` : `${downColor}55`,
        }))
      );

      ma5Series.setData(
        bars
          .filter((b) => b.ma5 != null)
          .map((b) => ({ time: b.time as Time, value: b.ma5 as number }))
      );

      ma20Series.setData(
        bars
          .filter((b) => b.ma20 != null)
          .map((b) => ({ time: b.time as Time, value: b.ma20 as number }))
      );

      if (bollUpperSeries && bollLowerSeries) {
        bollUpperSeries.setData(
          bars
            .filter((b) => b.boll_upper != null)
            .map((b) => ({ time: b.time as Time, value: b.boll_upper as number }))
        );
        bollLowerSeries.setData(
          bars
            .filter((b) => b.boll_lower != null)
            .map((b) => ({ time: b.time as Time, value: b.boll_lower as number }))
        );
      }

      // Build buy/sell/open/close markers for the active symbol (only on 1d native bars)
      if (timeframe === '1d') {
        const symbolFills = fills
          .filter((f) => f.symbol === symbol && f.date)
          .sort((a, b) => a.timestamp - b.timestamp);

        const markers: SeriesMarker<Time>[] = symbolFills.map((f) => {
          const isBuy = f.side.toUpperCase() === 'BUY';
          const offsetTag =
            f.offset === 'Open'
              ? isBuy
                ? '开多'
                : '开空'
              : f.offset.startsWith('Close')
              ? isBuy
                ? '平空'
                : '平多'
              : isBuy
              ? '买'
              : '卖';

          return {
            time: f.date as Time,
            position: isBuy ? 'belowBar' : 'aboveBar',
            color: isBuy ? upColor : downColor,
            shape: isBuy ? 'arrowUp' : 'arrowDown',
            text: `${offsetTag} @${Number(f.price).toFixed(2)}`,
          };
        });

        candleSeries.setMarkers(markers);
      }

      chart.timeScale().fitContent();
    }

    const handleRange = () => {
      const cb = rangeCbRef.current;
      if (!cb) return;
      const vr = chart.timeScale().getVisibleRange();
      if (vr && typeof vr.from === 'string' && typeof vr.to === 'string') {
        cb({ from: vr.from, to: vr.to });
      }
    };
    chart.timeScale().subscribeVisibleTimeRangeChange(handleRange);

    const resizeObserver = new ResizeObserver((entries) => {
      const rect = entries[0]?.contentRect;
      if (rect && rect.width > 0) {
        chart.applyOptions({ width: Math.floor(rect.width) });
      }
    });
    resizeObserver.observe(el);

    return () => {
      chart.timeScale().unsubscribeVisibleTimeRangeChange(handleRange);
      resizeObserver.disconnect();
      chart.remove();
      chartRef.current = null;
    };
  }, [symbol, timeframe, bars, fills, colorScheme, showBoll]);

  return (
    <div className="panel-card rounded-xl overflow-hidden">
      <div className="px-3.5 py-2 border-b border-[#1f293d] flex items-center justify-between flex-wrap gap-2 text-xs">
        <div className="flex items-center gap-3">
          <span className="font-mono font-semibold text-slate-100">{symbol}</span>
          <span className="text-amber-400 font-mono text-[11px]">● MA5</span>
          <span className="text-sky-400 font-mono text-[11px]">● MA20</span>
          <button
            type="button"
            onClick={() => setShowBoll((v) => !v)}
            className={`font-mono text-[11px] px-1.5 py-0.5 rounded border transition ${
              showBoll
                ? 'text-violet-300 border-violet-500/40 bg-violet-500/15'
                : 'text-slate-500 border-[#253149]'
            }`}
          >
            BOLL(20,2)
          </button>
          {lastRsi != null && (
            <span className="text-[11px] font-mono text-slate-300 bg-[#1a2234] px-1.5 py-0.5 rounded">
              RSI(14): <span className="text-sky-300">{lastRsi.toFixed(1)}</span>
            </span>
          )}
        </div>

        <div className="flex items-center gap-1.5">
          {(['1d', '5d', '1w'] as const).map((tf) => (
            <button
              key={tf}
              type="button"
              onClick={() => onTimeframeChange(tf)}
              className={`px-2 py-0.5 rounded text-[11px] font-mono border transition ${
                timeframe === tf
                  ? 'bg-sky-500/20 text-sky-300 border-sky-500/40'
                  : 'bg-[#0e131d] text-slate-400 border-[#1f293d] hover:text-slate-200'
              }`}
            >
              {tf === '1d' ? '日线' : tf === '5d' ? '5日' : '周线'}
            </button>
          ))}
        </div>
      </div>
      <div ref={containerRef} className="w-full h-[360px]" />
    </div>
  );
});
