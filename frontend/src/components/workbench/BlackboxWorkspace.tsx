import React, { useState } from 'react';
import { Camera, Copy, Download, Cpu } from 'lucide-react';
import { useTheme } from '../../contexts/ThemeContext';
import { BlackboxSnapshot, omniApi } from '../../utils/omniApi';
import { toast } from 'sonner';
import { Button } from '../ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '../ui/card';
import { Input } from '../ui/input';

const MCP_CONFIG_SNIPPET = JSON.stringify(
  {
    mcpServers: {
      omnidebug: {
        command: 'cargo',
        args: ['run', '--quiet', '--bin', 'omnidebug-mcp'],
      },
    },
  },
  null,
  2
);

export const BlackboxWorkspace: React.FC = () => {
  const { colors } = useTheme();
  const [reason, setReason] = useState('manual-operator-audit');
  const [snapshot, setSnapshot] = useState<BlackboxSnapshot | null>(null);
  const [busy, setBusy] = useState(false);

  const handleFreeze = async () => {
    setBusy(true);
    try {
      const snap = await omniApi.freezeBlackboxSnapshot(reason.trim() || 'manual-freeze');
      setSnapshot(snap);
      toast.success(`Blackbox snapshot frozen (${snap.frames.length} frames)`);
    } catch (err) {
      toast.error(`Blackbox freeze failed: ${err}`);
    } finally {
      setBusy(false);
    }
  };

  const handleDownloadJson = () => {
    if (!snapshot) return;
    const blob = new Blob([JSON.stringify(snapshot, null, 2)], {
      type: 'application/json',
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `blackbox-${Date.now()}.json`;
    a.click();
    URL.revokeObjectURL(url);
  };

  const handleCopyMcp = async () => {
    try {
      await navigator.clipboard.writeText(MCP_CONFIG_SNIPPET);
      toast.success('Copied omnidebug-mcp client config');
    } catch {
      toast.error('Clipboard write failed');
    }
  };

  return (
    <div className="flex-1 overflow-y-auto p-6 space-y-5">
      <div>
        <h2 className="text-lg font-semibold" style={{ color: colors.textPrimary }}>
          Flight-Recorder Blackbox & MCP Hub
        </h2>
        <p className="text-xs mt-0.5" style={{ color: colors.textSecondary }}>
          Freeze lock-free ring snapshots for post-mortem analysis, or connect external AI Agents via stdio MCP.
        </p>
      </div>

      {/* Freeze Snapshot Controls */}
      <Card
        className="shadow-none"
        style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}
      >
        <CardHeader className="p-4 pb-3">
          <CardTitle className="text-sm flex items-center gap-2" style={{ color: colors.textPrimary }}>
            <Camera size={15} style={{ color: colors.accent }} />
            Blackbox Ring Snapshot
          </CardTitle>
          <CardDescription className="text-xs" style={{ color: colors.textTertiary }}>
            Captures recent TX/RX frames across all active v2 channels with monotonic sequence numbers
          </CardDescription>
        </CardHeader>
        <CardContent className="p-4 pt-0 space-y-3">
          <div className="flex gap-2">
            <Input
              value={reason}
              onChange={(e) => setReason(e.target.value)}
              placeholder="Snapshot reason / tag"
              className="text-xs h-8 flex-1"
              style={{
                backgroundColor: colors.bgInput,
                borderColor: colors.border,
                color: colors.textPrimary,
              }}
            />
            <Button
              size="sm"
              onClick={handleFreeze}
              disabled={busy}
              style={{ backgroundColor: colors.accent, color: '#ffffff' }}
            >
              {busy ? 'Freezing...' : 'Freeze Snapshot'}
            </Button>
            {snapshot && (
              <Button
                variant="outline"
                size="sm"
                onClick={handleDownloadJson}
                style={{
                  backgroundColor: colors.buttonSecondaryBg,
                  color: colors.textPrimary,
                  borderColor: colors.border,
                }}
              >
                <Download size={13} className="mr-1.5" />
                Export JSON
              </Button>
            )}
          </div>

          {snapshot && (
            <div className="space-y-2 pt-1">
              <div className="text-xs font-mono" style={{ color: colors.textSecondary }}>
                Reason: {snapshot.reason} · Frames: {snapshot.frames.length} · Frozen at{' '}
                {snapshot.frozen_at_wall}
              </div>
              <div
                className="max-h-60 overflow-y-auto rounded-md border divide-y font-mono text-[11px]"
                style={{ backgroundColor: colors.bgInput, borderColor: colors.borderLight }}
              >
                {snapshot.frames.length === 0 ? (
                  <div className="p-3 text-center" style={{ color: colors.textTertiary }}>
                    Ring buffer is empty (no v2 channel frames captured yet).
                  </div>
                ) : (
                  snapshot.frames.map((f, idx) => (
                    <div
                      key={`${f.seq}-${idx}`}
                      className="px-3 py-1.5 flex items-center justify-between gap-3"
                      style={{ borderColor: colors.borderLight }}
                    >
                      <span style={{ color: colors.accent }}>#{f.seq}</span>
                      <span style={{ color: colors.textSecondary }}>{f.channel_id}</span>
                      <span style={{ color: colors.textPrimary }}>{f.dir.toUpperCase()}</span>
                      <span className="flex-1 truncate" style={{ color: colors.textPrimary }}>
                        {f.payload_hex}
                      </span>
                    </div>
                  ))
                )}
              </div>
            </div>
          )}
        </CardContent>
      </Card>

      {/* AI Agent MCP Stdio Config */}
      <Card
        className="shadow-none"
        style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}
      >
        <CardHeader className="p-4 pb-3 flex flex-row items-center justify-between space-y-0">
          <div>
            <CardTitle className="text-sm flex items-center gap-2" style={{ color: colors.textPrimary }}>
              <Cpu size={15} style={{ color: colors.accent }} />
              AI Agent MCP Server (stdio)
            </CardTitle>
            <CardDescription className="text-xs mt-0.5" style={{ color: colors.textTertiary }}>
              Exposes 12 safety-governed debugging tools to Claude Desktop, Cursor, or Gemini CLI
            </CardDescription>
          </div>
          <Button
            variant="outline"
            size="sm"
            onClick={handleCopyMcp}
            className="h-7 text-xs"
            style={{
              backgroundColor: colors.buttonSecondaryBg,
              color: colors.textPrimary,
              borderColor: colors.border,
            }}
          >
            <Copy size={12} className="mr-1.5" />
            Copy Config
          </Button>
        </CardHeader>
        <CardContent className="p-4 pt-0">
          <pre
            className="p-3 rounded-md border text-xs font-mono overflow-x-auto"
            style={{
              backgroundColor: colors.bgInput,
              borderColor: colors.borderLight,
              color: colors.textPrimary,
            }}
          >
            {MCP_CONFIG_SNIPPET}
          </pre>
        </CardContent>
      </Card>
    </div>
  );
};
