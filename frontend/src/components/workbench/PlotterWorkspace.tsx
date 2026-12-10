import React, { useEffect, useRef, useState } from 'react';
import {
  Activity,
  Circle,
  Download,
  Image as ImageIcon,
  Pause,
  Play,
  RotateCcw,
  Square,
  Trash2,
} from 'lucide-react';
import { useTheme } from '../../contexts/ThemeContext';
import { LogEntry } from '../../types';
import {
  CustomBinarySchema,
  parseFrame,
  ProtocolTemplateId,
} from '../../utils/protocolParser';
import { Button } from '../ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '../ui/card';
import { Switch } from '../ui/switch';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '../ui/select';
import { toast } from 'sonner';

interface PlotterWorkspaceProps {
  logs: LogEntry[];
  template: ProtocolTemplateId;
  customSchema: CustomBinarySchema;
}

interface DataSample {
  t: number; // ms relative or epoch
  values: Record<string, number>;
}

interface ChannelStats {
  name: string;
  color: string;
  visible: boolean;
  latest: number;
  min: number;
  max: number;
  avg: number;
}

const SERIES_PALETTE = [
  '#3b82f6',
  '#10b981',
  '#f59e0b',
  '#ef4444',
  '#a855f7',
  '#06b6d4',
  '#ec4899',
  '#84cc16',
];

const MAX_BUFFER_SAMPLES = 4000;

export const PlotterWorkspace: React.FC<PlotterWorkspaceProps> = ({
  logs,
  template,
  customSchema,
}) => {
  const { colors } = useTheme();
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const bufferRef = useRef<DataSample[]>([]);
  const recordedRef = useRef<DataSample[]>([]);
  const lastLogKeyRef = useRef<string | null>(null);
  const visibleMapRef = useRef<Record<string, boolean>>({});
  const pausedRef = useRef<boolean>(false);
  const windowSizeRef = useRef<number>(240);
  const isRecordingRef = useRef<boolean>(false);

  const [paused, setPaused] = useState(false);
  const [windowSize, setWindowSize] = useState<number>(240);
  const [simEnabled, setSimEnabled] = useState(false);
  const [isRecording, setIsRecording] = useState(false);
  const [recordedCount, setRecordedCount] = useState(0);
  const [playbackMode, setPlaybackMode] = useState(false);
  const [playbackPlaying, setPlaybackPlaying] = useState(false);
  const [playbackIndex, setPlaybackIndex] = useState(0);
  const [playbackSpeed, setPlaybackSpeed] = useState<number>(1);
  const [channelStats, setChannelStats] = useState<ChannelStats[]>([]);

  useEffect(() => {
    pausedRef.current = paused;
  }, [paused]);

  useEffect(() => {
    windowSizeRef.current = windowSize;
  }, [windowSize]);

  useEffect(() => {
    isRecordingRef.current = isRecording;
  }, [isRecording]);

  const pushSample = (values: Record<string, number>) => {
    const keys = Object.keys(values);
    if (keys.length === 0) return;
    const sample: DataSample = { t: Date.now(), values };
    keys.forEach((k) => {
      if (visibleMapRef.current[k] === undefined) {
        visibleMapRef.current[k] = true;
      }
    });
    const buf = bufferRef.current;
    buf.push(sample);
    if (buf.length > MAX_BUFFER_SAMPLES) {
      buf.splice(0, buf.length - MAX_BUFFER_SAMPLES);
    }
    if (isRecordingRef.current) {
      recordedRef.current.push(sample);
    }
  };

  // Ingest incoming live RX logs through the active Protocol Parser
  useEffect(() => {
    if (playbackMode || logs.length === 0) return;
    const latest = logs[logs.length - 1];
    const key = `${latest.session ?? 0}:${latest.seq ?? latest.timestamp}:${logs.length}`;
    if (latest.direction !== 'Received' || key === lastLogKeyRef.current) return;
    lastLogKeyRef.current = key;

    const parsed = parseFrame(
      template,
      { text: latest.display_text, rawBytes: latest.data },
      customSchema
    );
    if (!parsed.valid) return;
    const values: Record<string, number> = {};
    parsed.fields.forEach((f) => {
      if (typeof f.numericValue === 'number' && Number.isFinite(f.numericValue)) {
        values[f.name] = f.numericValue;
      }
    });
    pushSample(values);
  }, [logs, template, customSchema, playbackMode]);

  // Built-in 50Hz multi-channel telemetry simulator for instant testing
  useEffect(() => {
    if (!simEnabled || playbackMode) return;
    let phase = 0;
    const timer = window.setInterval(() => {
      phase += 0.08;
      const temp = Number((25 + Math.sin(phase) * 4.5 + (Math.random() - 0.5) * 0.4).toFixed(3));
      const rpm = Number((18 + Math.cos(phase * 0.6) * 6 + Math.sin(phase * 2.1) * 1.5).toFixed(3));
      const vbat = Number((12 + Math.sin(phase * 0.25) * 1.2 + (Math.random() - 0.5) * 0.15).toFixed(3));
      pushSample({ temp_c: temp, motor_a: rpm, vbat_v: vbat });
    }, 20);
    return () => window.clearInterval(timer);
  }, [simEnabled, playbackMode]);

  // Playback timer
  useEffect(() => {
    if (!playbackMode || !playbackPlaying) return;
    const intervalMs = Math.max(12, Math.round(30 / playbackSpeed));
    const timer = window.setInterval(() => {
      setPlaybackIndex((prev) => {
        const maxIdx = Math.max(0, recordedRef.current.length - 1);
        if (prev >= maxIdx) {
          setPlaybackPlaying(false);
          return maxIdx;
        }
        return prev + 1;
      });
    }, intervalMs);
    return () => window.clearInterval(timer);
  }, [playbackMode, playbackPlaying, playbackSpeed]);

  // Periodic lightweight stats refresh (4Hz) so React UI stays cheap while Canvas runs at 60fps
  useEffect(() => {
    const timer = window.setInterval(() => {
      if (isRecordingRef.current) {
        setRecordedCount(recordedRef.current.length);
      }
      const source = playbackMode
        ? recordedRef.current.slice(0, playbackIndex + 1)
        : bufferRef.current;
      const slice = source.slice(-windowSizeRef.current);
      if (slice.length === 0) {
        setChannelStats([]);
        return;
      }
      const names = Array.from(
        new Set(slice.flatMap((s) => Object.keys(s.values)))
      );
      const stats: ChannelStats[] = names.map((name, idx) => {
        let min = Infinity;
        let max = -Infinity;
        let sum = 0;
        let count = 0;
        let latest = 0;
        for (const s of slice) {
          const v = s.values[name];
          if (typeof v === 'number' && Number.isFinite(v)) {
            if (v < min) min = v;
            if (v > max) max = v;
            sum += v;
            count++;
            latest = v;
          }
        }
        return {
          name,
          color: SERIES_PALETTE[idx % SERIES_PALETTE.length],
          visible: visibleMapRef.current[name] !== false,
          latest,
          min: count > 0 ? min : 0,
          max: count > 0 ? max : 0,
          avg: count > 0 ? sum / count : 0,
        };
      });
      setChannelStats(stats);
    }, 250);
    return () => window.clearInterval(timer);
  }, [playbackMode, playbackIndex]);

  // 60fps High-DPI HTML5 Canvas Oscilloscope Renderer
  useEffect(() => {
    let rafId = 0;
    const render = () => {
      const canvas = canvasRef.current;
      if (canvas) {
        const rect = canvas.getBoundingClientRect();
        const dpr = window.devicePixelRatio || 1;
        const targetW = Math.max(1, Math.floor(rect.width * dpr));
        const targetH = Math.max(1, Math.floor(rect.height * dpr));
        if (canvas.width !== targetW || canvas.height !== targetH) {
          canvas.width = targetW;
          canvas.height = targetH;
        }
        const ctx = canvas.getContext('2d');
        if (ctx) {
          ctx.save();
          ctx.scale(dpr, dpr);
          const w = rect.width;
          const h = rect.height;
          const padL = 48;
          const padR = 14;
          const padT = 16;
          const padB = 26;
          const plotW = Math.max(1, w - padL - padR);
          const plotH = Math.max(1, h - padT - padB);

          // Background
          ctx.fillStyle = colors.bgInput;
          ctx.fillRect(0, 0, w, h);

          // Grid
          ctx.strokeStyle = colors.borderLight;
          ctx.lineWidth = 1;
          ctx.beginPath();
          for (let i = 0; i <= 4; i++) {
            const y = padT + (plotH * i) / 4;
            ctx.moveTo(padL, y);
            ctx.lineTo(w - padR, y);
          }
          for (let i = 0; i <= 6; i++) {
            const x = padL + (plotW * i) / 6;
            ctx.moveTo(x, padT);
            ctx.lineTo(x, h - padB);
          }
          ctx.stroke();

          const source = playbackMode
            ? recordedRef.current.slice(0, playbackIndex + 1)
            : bufferRef.current;
          const win = windowSizeRef.current;
          const slice = pausedRef.current && !playbackMode
            ? source.slice(-win)
            : source.slice(-win);

          if (slice.length >= 2) {
            const names = Array.from(
              new Set(slice.flatMap((s) => Object.keys(s.values)))
            );
            let yMin = Infinity;
            let yMax = -Infinity;
            for (const name of names) {
              if (visibleMapRef.current[name] === false) continue;
              for (const s of slice) {
                const v = s.values[name];
                if (typeof v === 'number' && Number.isFinite(v)) {
                  if (v < yMin) yMin = v;
                  if (v > yMax) yMax = v;
                }
              }
            }
            if (!Number.isFinite(yMin) || !Number.isFinite(yMax)) {
              yMin = 0;
              yMax = 10;
            }
            if (Math.abs(yMax - yMin) < 1e-6) {
              yMin -= 1;
              yMax += 1;
            } else {
              const margin = (yMax - yMin) * 0.1;
              yMin -= margin;
              yMax += margin;
            }

            // Y-axis ticks
            ctx.fillStyle = colors.textTertiary;
            ctx.font = '10px monospace';
            ctx.textAlign = 'right';
            ctx.textBaseline = 'middle';
            for (let i = 0; i <= 4; i++) {
              const val = yMax - ((yMax - yMin) * i) / 4;
              const y = padT + (plotH * i) / 4;
              ctx.fillText(val.toFixed(1), padL - 6, y);
            }

            // Draw each visible series
            names.forEach((name, idx) => {
              if (visibleMapRef.current[name] === false) return;
              ctx.strokeStyle = SERIES_PALETTE[idx % SERIES_PALETTE.length];
              ctx.lineWidth = 1.75;
              ctx.beginPath();
              let started = false;
              const denom = Math.max(1, slice.length - 1);
              for (let i = 0; i < slice.length; i++) {
                const v = slice[i].values[name];
                if (typeof v !== 'number' || !Number.isFinite(v)) continue;
                const x = padL + (i / denom) * plotW;
                const y = padT + ((yMax - v) / (yMax - yMin)) * plotH;
                if (!started) {
                  ctx.moveTo(x, y);
                  started = true;
                } else {
                  ctx.lineTo(x, y);
                }
              }
              ctx.stroke();
            });
          } else {
            ctx.fillStyle = colors.textTertiary;
            ctx.font = '12px sans-serif';
            ctx.textAlign = 'center';
            ctx.textBaseline = 'middle';
            ctx.fillText(
              'Waiting for numeric telemetry... Toggle "Demo Signal" or stream data on a connected port.',
              w / 2,
              h / 2
            );
          }

          ctx.restore();
        }
      }
      rafId = window.requestAnimationFrame(render);
    };
    rafId = window.requestAnimationFrame(render);
    return () => window.cancelAnimationFrame(rafId);
  }, [colors, playbackMode, playbackIndex]);

  const handleToggleChannel = (name: string) => {
    visibleMapRef.current[name] = visibleMapRef.current[name] === false;
    setChannelStats((prev) =>
      prev.map((c) => (c.name === name ? { ...c, visible: !c.visible } : c))
    );
  };

  const handleClear = () => {
    bufferRef.current = [];
    setChannelStats([]);
    toast.success('Waveform buffer cleared');
  };

  const handleToggleRecord = () => {
    if (!isRecording) {
      recordedRef.current = [];
      setRecordedCount(0);
      setPlaybackMode(false);
      setPlaybackPlaying(false);
      setIsRecording(true);
      toast.info('Session recording started');
    } else {
      setIsRecording(false);
      setRecordedCount(recordedRef.current.length);
      toast.success(`Recorded ${recordedRef.current.length} samples`);
    }
  };

  const handleEnterPlayback = () => {
    if (recordedRef.current.length === 0) {
      toast.warning('No recorded session yet. Click Record first.');
      return;
    }
    setSimEnabled(false);
    setPlaybackMode(true);
    setPlaybackIndex(Math.min(windowSize, recordedRef.current.length - 1));
    setPlaybackPlaying(true);
  };

  const handleExitPlayback = () => {
    setPlaybackPlaying(false);
    setPlaybackMode(false);
  };

  const handleExportPng = () => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const url = canvas.toDataURL('image/png');
    const a = document.createElement('a');
    a.href = url;
    a.download = `waveform-${Date.now()}.png`;
    a.click();
    toast.success('Exported waveform chart as PNG');
  };

  const handleExportCsv = () => {
    const source = playbackMode ? recordedRef.current : bufferRef.current;
    if (source.length === 0) {
      toast.warning('No waveform data to export');
      return;
    }
    const headers = Array.from(new Set(source.flatMap((s) => Object.keys(s.values))));
    const lines = [
      ['timestamp_ms', ...headers].join(','),
      ...source.map((s) =>
        [s.t, ...headers.map((h) => (s.values[h] !== undefined ? s.values[h] : ''))].join(',')
      ),
    ];
    const blob = new Blob([lines.join('\n')], { type: 'text/csv;charset=utf-8;' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `waveform-${Date.now()}.csv`;
    a.click();
    URL.revokeObjectURL(url);
    toast.success(`Exported ${source.length} samples to CSV`);
  };

  return (
    <div className="flex-1 overflow-y-auto p-6 space-y-5">
      {/* Header & Toolbar */}
      <div className="flex items-center justify-between gap-4 flex-wrap">
        <div>
          <h2 className="text-lg font-semibold flex items-center gap-2" style={{ color: colors.textPrimary }}>
            <Activity size={18} style={{ color: colors.accent }} />
            Real-time Waveform Plotter & Playback
          </h2>
          <p className="text-xs mt-0.5" style={{ color: colors.textSecondary }}>
            60fps HTML5 Canvas oscilloscope fed by the active Protocol Parser ({template}), with recording & PNG/CSV export.
          </p>
        </div>

        <div className="flex items-center gap-2 flex-wrap">
          <div className="flex items-center gap-2 text-xs mr-2" style={{ color: colors.textSecondary }}>
            <span>Demo Signal</span>
            <Switch
              checked={simEnabled}
              onCheckedChange={(v) => {
                if (v && playbackMode) setPlaybackMode(false);
                setSimEnabled(v);
              }}
            />
          </div>

          <Select
            value={String(windowSize)}
            onValueChange={(v) => setWindowSize(Number(v))}
          >
            <SelectTrigger
              className="h-8 w-28 text-xs"
              style={{
                backgroundColor: colors.bgInput,
                borderColor: colors.border,
                color: colors.textPrimary,
              }}
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent
              style={{
                backgroundColor: colors.bgSurface,
                borderColor: colors.border,
                color: colors.textPrimary,
              }}
            >
              <SelectItem value="120">120 pts</SelectItem>
              <SelectItem value="240">240 pts</SelectItem>
              <SelectItem value="600">600 pts</SelectItem>
              <SelectItem value="1500">1500 pts</SelectItem>
            </SelectContent>
          </Select>

          <Button
            variant="outline"
            size="sm"
            onClick={() => setPaused((p) => !p)}
            style={{
              backgroundColor: colors.buttonSecondaryBg,
              borderColor: colors.border,
              color: colors.textPrimary,
            }}
          >
            {paused ? <Play size={13} className="mr-1.5" /> : <Pause size={13} className="mr-1.5" />}
            {paused ? 'Resume' : 'Pause'}
          </Button>

          <Button
            variant="outline"
            size="sm"
            onClick={handleToggleRecord}
            style={{
              backgroundColor: isRecording ? colors.danger : colors.buttonSecondaryBg,
              borderColor: isRecording ? colors.danger : colors.border,
              color: isRecording ? '#ffffff' : colors.textPrimary,
            }}
          >
            {isRecording ? (
              <Square size={12} className="mr-1.5" />
            ) : (
              <Circle size={12} className="mr-1.5" style={{ color: colors.danger }} />
            )}
            {isRecording ? `Stop (${recordedCount})` : 'Record'}
          </Button>

          <Button
            variant="outline"
            size="sm"
            onClick={handleExportPng}
            style={{
              backgroundColor: colors.buttonSecondaryBg,
              borderColor: colors.border,
              color: colors.textPrimary,
            }}
          >
            <ImageIcon size={13} className="mr-1.5" />
            PNG
          </Button>

          <Button
            variant="outline"
            size="sm"
            onClick={handleExportCsv}
            style={{
              backgroundColor: colors.buttonSecondaryBg,
              borderColor: colors.border,
              color: colors.textPrimary,
            }}
          >
            <Download size={13} className="mr-1.5" />
            CSV
          </Button>

          <Button
            variant="ghost"
            size="icon"
            onClick={handleClear}
            className="h-8 w-8"
            style={{ color: colors.danger }}
          >
            <Trash2 size={14} />
          </Button>
        </div>
      </div>

      {/* Main Oscilloscope Canvas Card */}
      <Card className="shadow-none" style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}>
        <CardContent className="p-4">
          <div className="w-full h-[340px] rounded-md overflow-hidden border" style={{ borderColor: colors.borderLight }}>
            <canvas ref={canvasRef} className="w-full h-full block" />
          </div>
        </CardContent>
      </Card>

      {/* Session Playback Controls */}
      {(recordedCount > 0 || playbackMode) && (
        <Card className="shadow-none" style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}>
          <CardHeader className="p-4 pb-2 flex flex-row items-center justify-between space-y-0">
            <div>
              <CardTitle className="text-sm" style={{ color: colors.textPrimary }}>
                Session Recording & Playback ({recordedCount} samples)
              </CardTitle>
              <CardDescription className="text-xs" style={{ color: colors.textTertiary }}>
                {playbackMode
                  ? `Replaying sample ${playbackIndex + 1} / ${recordedRef.current.length}`
                  : 'Enter playback mode to scrub and analyze your recorded session'}
              </CardDescription>
            </div>
            <div className="flex items-center gap-2">
              {!playbackMode ? (
                <Button
                  size="sm"
                  onClick={handleEnterPlayback}
                  style={{ backgroundColor: colors.accent, color: '#ffffff' }}
                >
                  <Play size={12} className="mr-1.5" />
                  Replay Session
                </Button>
              ) : (
                <>
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => setPlaybackPlaying((p) => !p)}
                    style={{
                      backgroundColor: colors.buttonSecondaryBg,
                      borderColor: colors.border,
                      color: colors.textPrimary,
                    }}
                  >
                    {playbackPlaying ? <Pause size={12} className="mr-1" /> : <Play size={12} className="mr-1" />}
                    {playbackPlaying ? 'Pause' : 'Play'}
                  </Button>
                  <Select
                    value={String(playbackSpeed)}
                    onValueChange={(v) => setPlaybackSpeed(Number(v))}
                  >
                    <SelectTrigger
                      className="h-8 w-20 text-xs"
                      style={{
                        backgroundColor: colors.bgInput,
                        borderColor: colors.border,
                        color: colors.textPrimary,
                      }}
                    >
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent
                      style={{
                        backgroundColor: colors.bgSurface,
                        borderColor: colors.border,
                        color: colors.textPrimary,
                      }}
                    >
                      <SelectItem value="0.5">0.5x</SelectItem>
                      <SelectItem value="1">1x</SelectItem>
                      <SelectItem value="2">2x</SelectItem>
                    </SelectContent>
                  </Select>
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={handleExitPlayback}
                    style={{
                      backgroundColor: colors.buttonSecondaryBg,
                      borderColor: colors.border,
                      color: colors.textPrimary,
                    }}
                  >
                    <RotateCcw size={12} className="mr-1" />
                    Back to Live
                  </Button>
                </>
              )}
            </div>
          </CardHeader>
          {playbackMode && (
            <CardContent className="p-4 pt-2">
              <input
                type="range"
                min={0}
                max={Math.max(0, recordedRef.current.length - 1)}
                value={playbackIndex}
                onChange={(e) => {
                  setPlaybackPlaying(false);
                  setPlaybackIndex(Number(e.target.value));
                }}
                className="w-full accent-blue-500 cursor-pointer"
              />
            </CardContent>
          )}
        </Card>
      )}

      {/* Multi-Channel Legend & Live Stats */}
      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
        {channelStats.map((ch) => (
          <Card
            key={ch.name}
            onClick={() => handleToggleChannel(ch.name)}
            className="cursor-pointer shadow-none transition-opacity"
            style={{
              backgroundColor: colors.bgSurface,
              borderColor: ch.visible ? ch.color : colors.border,
              opacity: ch.visible ? 1 : 0.45,
            }}
          >
            <CardContent className="p-3.5 space-y-1.5">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2 min-w-0">
                  <span
                    className="w-2.5 h-2.5 rounded-full shrink-0"
                    style={{ backgroundColor: ch.color }}
                  />
                  <span className="text-xs font-mono font-semibold truncate" style={{ color: colors.textPrimary }}>
                    {ch.name}
                  </span>
                </div>
                <span className="text-sm font-bold font-mono" style={{ color: ch.color }}>
                  {ch.latest.toFixed(2)}
                </span>
              </div>
              <div className="flex items-center justify-between text-[11px] font-mono" style={{ color: colors.textTertiary }}>
                <span>min {ch.min.toFixed(1)}</span>
                <span>avg {ch.avg.toFixed(1)}</span>
                <span>max {ch.max.toFixed(1)}</span>
              </div>
            </CardContent>
          </Card>
        ))}
      </div>
    </div>
  );
};
