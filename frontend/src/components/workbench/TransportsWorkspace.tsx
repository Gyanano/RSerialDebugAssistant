import React, { useEffect, useState } from 'react';
import { RefreshCw, Plug, Unplug, Radar } from 'lucide-react';
import { useTheme } from '../../contexts/ThemeContext';
import { EndpointDescriptor, omniApi, TransportKindInfo } from '../../utils/omniApi';
import { toast } from 'sonner';
import { Button } from '../ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '../ui/card';
import { Input } from '../ui/input';
import { Label } from '../ui/label';
import { Textarea } from '../ui/textarea';

interface TransportsWorkspaceProps {
  openChannels: string[];
  onChannelsChanged: () => void;
}

const DEFAULT_CONFIGS: Record<string, string> = {
  uart: JSON.stringify({ port_name: 'COM3', baud_rate: 115200 }, null, 2),
  tcp: JSON.stringify({ host: '127.0.0.1', port: 9000 }, null, 2),
  udp: JSON.stringify(
    { bind_addr: '127.0.0.1:0', remote_addr: '127.0.0.1:9001' },
    null,
    2
  ),
  can: JSON.stringify(
    { interface: 'vcan0', bitrate: 500000, fd_mode: false, filter_ids: [] },
    null,
    2
  ),
  ble: JSON.stringify(
    {
      device_id: 'vble:nus-sim',
      service_uuid: '6E400001-B5A3-F393-E0A9-E50E24DCCA9E',
      notify_char_uuid: '6E400003-B5A3-F393-E0A9-E50E24DCCA9E',
      write_char_uuid: '6E400002-B5A3-F393-E0A9-E50E24DCCA9E',
      mtu: 244,
    },
    null,
    2
  ),
};

export const TransportsWorkspace: React.FC<TransportsWorkspaceProps> = ({
  openChannels,
  onChannelsChanged,
}) => {
  const { colors } = useTheme();
  const [transports, setTransports] = useState<TransportKindInfo[]>([]);
  const [selectedKind, setSelectedKind] = useState<string>('can');
  const [endpoints, setEndpoints] = useState<EndpointDescriptor[]>([]);
  const [channelId, setChannelId] = useState<string>('can:vcan0');
  const [configText, setConfigText] = useState<string>(DEFAULT_CONFIGS.can);
  const [busy, setBusy] = useState(false);

  const loadTransports = async () => {
    try {
      const list = await omniApi.listTransports();
      setTransports(list);
    } catch (err) {
      toast.error(`Failed to list transports: ${err}`);
    }
  };

  const discover = async (kind: string) => {
    setBusy(true);
    try {
      const found = await omniApi.discoverEndpoints(kind);
      setEndpoints(found);
      if (found.length > 0) {
        setChannelId(found[0].channel_id);
      }
    } catch (err) {
      toast.error(`Discovery failed for ${kind}: ${err}`);
    } finally {
      setBusy(false);
    }
  };

  useEffect(() => {
    loadTransports();
    discover('can');
  }, []);

  const handleSelectKind = (kind: string) => {
    setSelectedKind(kind);
    setChannelId(`${kind}:default`);
    setConfigText(DEFAULT_CONFIGS[kind] ?? '{}');
    discover(kind);
  };

  const handleOpenChannel = async () => {
    setBusy(true);
    try {
      const parsed = JSON.parse(configText);
      const id = channelId.trim() || `${selectedKind}:${Date.now()}`;
      await omniApi.openChannel(selectedKind, id, parsed);
      toast.success(`Opened channel ${id}`);
      onChannelsChanged();
    } catch (err) {
      toast.error(`Open channel failed: ${err}`);
    } finally {
      setBusy(false);
    }
  };

  const handleCloseChannel = async (id: string) => {
    try {
      await omniApi.closeChannel(id);
      toast.success(`Closed channel ${id}`);
      onChannelsChanged();
    } catch (err) {
      toast.error(`Close channel failed: ${err}`);
    }
  };

  return (
    <div className="flex-1 overflow-y-auto p-6 space-y-5">
      <div className="flex items-center justify-between gap-4">
        <div>
          <h2 className="text-lg font-semibold" style={{ color: colors.textPrimary }}>
            Multi-Transport Hub
          </h2>
          <p className="text-xs mt-0.5" style={{ color: colors.textSecondary }}>
            Media-agnostic transport registry supporting UART, TCP, UDP, CAN, and BLE GATT channels.
          </p>
        </div>
        <Button
          variant="outline"
          size="sm"
          onClick={loadTransports}
          style={{
            backgroundColor: colors.buttonSecondaryBg,
            color: colors.textPrimary,
            borderColor: colors.border,
          }}
        >
          <RefreshCw size={13} className="mr-1.5" />
          Reload Registry
        </Button>
      </div>

      {/* Transport Kind Selector Cards */}
      <div className="grid grid-cols-2 md:grid-cols-5 gap-3">
        {(transports.length > 0
          ? transports
          : ['uart', 'tcp', 'udp', 'can', 'ble'].map((k) => ({
              kind: k,
              is_message_oriented: k !== 'uart' && k !== 'tcp',
              max_mtu: 4096,
              supports_flow_signals: k === 'uart',
              config_schema: {},
            }))
        ).map((t) => {
          const active = t.kind === selectedKind;
          return (
            <Card
              key={t.kind}
              onClick={() => handleSelectKind(t.kind)}
              className="cursor-pointer transition-all shadow-none"
              style={{
                backgroundColor: active ? colors.bgHover : colors.bgSurface,
                borderColor: active ? colors.accent : colors.border,
              }}
            >
              <CardContent className="p-3.5">
                <div className="text-xs font-mono uppercase tracking-wider" style={{ color: colors.accent }}>
                  {t.kind}
                </div>
                <div className="text-sm font-medium mt-1 truncate" style={{ color: colors.textPrimary }}>
                  {t.kind.toUpperCase()} · {t.is_message_oriented ? 'Packet' : 'Stream'}
                </div>
              </CardContent>
            </Card>
          );
        })}
      </div>

      {/* Two-column Discovery + Channel Config */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-5">
        {/* Left: Endpoint Discovery & Active Channels */}
        <div className="space-y-4">
          <Card
            className="shadow-none"
            style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}
          >
            <CardHeader className="p-4 pb-3 flex flex-row items-center justify-between space-y-0">
              <div>
                <CardTitle className="text-sm flex items-center gap-1.5" style={{ color: colors.textPrimary }}>
                  <Radar size={14} style={{ color: colors.accent }} />
                  Discovered Endpoints ({selectedKind.toUpperCase()})
                </CardTitle>
                <CardDescription className="text-xs mt-0.5" style={{ color: colors.textTertiary }}>
                  Click any endpoint to prefill channel ID
                </CardDescription>
              </div>
              <Button
                variant="outline"
                size="sm"
                onClick={() => discover(selectedKind)}
                disabled={busy}
                className="h-7 text-xs"
                style={{
                  backgroundColor: colors.buttonSecondaryBg,
                  color: colors.textPrimary,
                  borderColor: colors.border,
                }}
              >
                Scan
              </Button>
            </CardHeader>
            <CardContent className="p-4 pt-0 space-y-2">
              {endpoints.length === 0 ? (
                <div className="text-xs py-3" style={{ color: colors.textTertiary }}>
                  No endpoints discovered automatically. You can still configure and open a channel manually on the right.
                </div>
              ) : (
                endpoints.map((ep) => (
                  <button
                    key={ep.channel_id}
                    type="button"
                    onClick={() => setChannelId(ep.channel_id)}
                    className="w-full text-left px-3 py-2 rounded-md border flex items-center justify-between transition-colors"
                    style={{
                      backgroundColor: colors.bgInput,
                      borderColor: colors.borderLight,
                      color: colors.textPrimary,
                    }}
                  >
                    <div className="min-w-0">
                      <div className="text-xs font-mono truncate">{ep.channel_id}</div>
                      <div className="text-[11px] truncate" style={{ color: colors.textSecondary }}>
                        {ep.display_name}
                      </div>
                    </div>
                    <span className="text-[10px] font-mono ml-2" style={{ color: colors.accent }}>
                      Select
                    </span>
                  </button>
                ))
              )}
            </CardContent>
          </Card>

          <Card
            className="shadow-none"
            style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}
          >
            <CardHeader className="p-4 pb-3">
              <CardTitle className="text-sm" style={{ color: colors.textPrimary }}>
                Active v2 Channels ({openChannels.length})
              </CardTitle>
            </CardHeader>
            <CardContent className="p-4 pt-0 space-y-2">
              {openChannels.length === 0 ? (
                <div className="text-xs py-2" style={{ color: colors.textTertiary }}>
                  No v2 channels open yet. Try opening <span className="font-mono">can:vcan0</span> or{' '}
                  <span className="font-mono">ble:vble:nus-sim</span> to test instant loopback.
                </div>
              ) : (
                openChannels.map((ch) => (
                  <div
                    key={ch}
                    className="flex items-center justify-between px-3 py-2 rounded-md border"
                    style={{ backgroundColor: colors.bgInput, borderColor: colors.borderLight }}
                  >
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="w-2 h-2 rounded-full" style={{ backgroundColor: colors.success }} />
                      <span className="text-xs font-mono truncate" style={{ color: colors.textPrimary }}>
                        {ch}
                      </span>
                    </div>
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => handleCloseChannel(ch)}
                      className="h-7 px-2 text-xs"
                      style={{ color: colors.danger }}
                    >
                      <Unplug size={12} className="mr-1" />
                      Close
                    </Button>
                  </div>
                ))
              )}
            </CardContent>
          </Card>
        </div>

        {/* Right: Schema-Driven Channel Launcher */}
        <Card
          className="shadow-none"
          style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}
        >
          <CardHeader className="p-4 pb-3">
            <CardTitle className="text-sm" style={{ color: colors.textPrimary }}>
              Open {selectedKind.toUpperCase()} Channel
            </CardTitle>
            <CardDescription className="text-xs" style={{ color: colors.textTertiary }}>
              Configure transport JSON payload and launch an isolated ChannelRuntime
            </CardDescription>
          </CardHeader>
          <CardContent className="p-4 pt-0 space-y-3.5">
            <div className="space-y-1.5">
              <Label className="text-xs" style={{ color: colors.textSecondary }}>
                Channel ID
              </Label>
              <Input
                value={channelId}
                onChange={(e) => setChannelId(e.target.value)}
                className="font-mono text-xs h-8"
                style={{
                  backgroundColor: colors.bgInput,
                  borderColor: colors.border,
                  color: colors.textPrimary,
                }}
              />
            </div>

            <div className="space-y-1.5">
              <Label className="text-xs" style={{ color: colors.textSecondary }}>
                Transport Config (JSON)
              </Label>
              <Textarea
                rows={10}
                value={configText}
                onChange={(e) => setConfigText(e.target.value)}
                className="font-mono text-xs"
                style={{
                  backgroundColor: colors.bgInput,
                  borderColor: colors.border,
                  color: colors.textPrimary,
                }}
              />
            </div>

            <Button
              onClick={handleOpenChannel}
              disabled={busy}
              className="w-full"
              style={{ backgroundColor: colors.accent, color: '#ffffff' }}
            >
              <Plug size={14} className="mr-1.5" />
              {busy ? 'Opening...' : 'Open Channel'}
            </Button>
          </CardContent>
        </Card>
      </div>
    </div>
  );
};
