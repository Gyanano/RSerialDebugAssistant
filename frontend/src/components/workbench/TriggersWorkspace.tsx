import React, { useState } from 'react';
import {
  BellRing,
  Plus,
  Trash2,
  Cable,
  Send,
  Play,
  AlertTriangle,
  Info,
  AlertOctagon,
} from 'lucide-react';
import { useTheme } from '../../contexts/ThemeContext';
import {
  AlertSeverity,
  DataTriggerRule,
  ThresholdOp,
  TriggerEvent,
  TriggerKind,
} from '../../utils/dataTriggers';
import { omniApi } from '../../utils/omniApi';
import { Button } from '../ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '../ui/card';
import { Input } from '../ui/input';
import { Label } from '../ui/label';
import { Switch } from '../ui/switch';
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '../ui/select';
import { toast } from 'sonner';

interface TriggersWorkspaceProps {
  rules: DataTriggerRule[];
  onRulesChange: (rules: DataTriggerRule[]) => void;
  events: TriggerEvent[];
  onClearEvents: () => void;
  onChannelsChanged: () => void;
}

interface LoopbackMessage {
  id: string;
  port: 'VCOM-A' | 'VCOM-B';
  payload: string;
  ts: string;
}

export const TriggersWorkspace: React.FC<TriggersWorkspaceProps> = ({
  rules,
  onRulesChange,
  events,
  onClearEvents,
  onChannelsChanged,
}) => {
  const { colors } = useTheme();
  const [loopbackMode, setLoopbackMode] = useState<'echo' | 'modbus' | 'telemetry'>('echo');
  const [txInput, setTxInput] = useState('PING');
  const [loopbackLog, setLoopbackLog] = useState<LoopbackMessage[]>([]);
  const [launching, setLaunching] = useState(false);

  const handleAddRule = () => {
    const next: DataTriggerRule = {
      id: `trig-${Date.now()}`,
      name: `Alert ${rules.length + 1}`,
      enabled: true,
      kind: 'pattern',
      pattern: 'WARN',
      isRegex: false,
      fieldName: 'temp',
      operator: '>',
      threshold: 50,
      severity: 'warning',
      cooldownMs: 1000,
    };
    onRulesChange([...rules, next]);
  };

  const handleUpdateRule = (id: string, patch: Partial<DataTriggerRule>) => {
    onRulesChange(rules.map((r) => (r.id === id ? { ...r, ...patch } : r)));
  };

  const handleDeleteRule = (id: string) => {
    onRulesChange(rules.filter((r) => r.id !== id));
  };

  const handleLaunchVirtualTransport = async (kind: 'can' | 'ble') => {
    setLaunching(true);
    try {
      if (kind === 'can') {
        await omniApi.openChannel('can', 'can:vcan0', {
          interface: 'vcan0',
          bitrate: 500000,
          fd_mode: false,
          filter_ids: [],
        });
        toast.success('Opened virtual CAN loopback channel can:vcan0');
      } else {
        await omniApi.openChannel('ble', 'ble:vble:nus-sim', {
          device_id: 'vble:nus-sim',
          service_uuid: '6E400001-B5A3-F393-E0A9-E50E24DCCA9E',
          notify_char_uuid: '6E400003-B5A3-F393-E0A9-E50E24DCCA9E',
          write_char_uuid: '6E400002-B5A3-F393-E0A9-E50E24DCCA9E',
          mtu: 244,
        });
        toast.success('Opened virtual BLE NUS loopback channel ble:vble:nus-sim');
      }
      onChannelsChanged();
    } catch (err) {
      toast.error(`Failed to launch virtual channel: ${err}`);
    } finally {
      setLaunching(false);
    }
  };

  const handleLoopbackSend = () => {
    const payload = txInput.trim();
    if (!payload) return;
    const ts = new Date().toLocaleTimeString();
    let reply = payload;
    if (loopbackMode === 'modbus') {
      reply = '01 03 04 00 17 00 2A 3B F1';
    } else if (loopbackMode === 'telemetry') {
      const t = (24 + Math.random() * 6).toFixed(2);
      const h = (55 + Math.random() * 8).toFixed(1);
      reply = `temp=${t}, hum=${h}, vbat=3.74`;
    }
    setLoopbackLog((prev) => [
      ...prev.slice(-30),
      { id: `${Date.now()}-a`, port: 'VCOM-A', payload, ts },
      { id: `${Date.now()}-b`, port: 'VCOM-B', payload: reply, ts },
    ]);
  };

  const severityColor = (sev: AlertSeverity) => {
    if (sev === 'critical') return colors.danger;
    if (sev === 'warning') return colors.warning;
    return colors.accent;
  };

  return (
    <div className="flex-1 overflow-y-auto p-6 space-y-5">
      {/* Header */}
      <div>
        <h2 className="text-lg font-semibold flex items-center gap-2" style={{ color: colors.textPrimary }}>
          <BellRing size={18} style={{ color: colors.accent }} />
          Data Triggers, Alerts & Virtual Loopback
        </h2>
        <p className="text-xs mt-0.5" style={{ color: colors.textSecondary }}>
          Monitor live streams for fault patterns or numeric threshold breaches, and test with zero-hardware virtual loopback pairs.
        </p>
      </div>

      {/* Data Triggers & Alert History */}
      <div className="grid grid-cols-1 lg:grid-cols-5 gap-5">
        <Card
          className="lg:col-span-3 shadow-none"
          style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}
        >
          <CardHeader className="p-4 pb-3 flex flex-row items-center justify-between space-y-0">
            <div>
              <CardTitle className="text-sm" style={{ color: colors.textPrimary }}>
                Trigger Rules ({rules.length})
              </CardTitle>
              <CardDescription className="text-xs mt-0.5" style={{ color: colors.textTertiary }}>
                Evaluated automatically on every incoming RX frame
              </CardDescription>
            </div>
            <Button
              variant="outline"
              size="sm"
              onClick={handleAddRule}
              className="h-7 text-xs"
              style={{
                backgroundColor: colors.buttonSecondaryBg,
                borderColor: colors.border,
                color: colors.textPrimary,
              }}
            >
              <Plus size={12} className="mr-1" />
              Add Trigger
            </Button>
          </CardHeader>
          <CardContent className="p-4 pt-0 space-y-2.5">
            {rules.map((rule) => (
              <div
                key={rule.id}
                className="p-3 rounded-lg border space-y-2"
                style={{
                  backgroundColor: colors.bgInput,
                  borderColor: rule.enabled ? severityColor(rule.severity) : colors.borderLight,
                }}
              >
                <div className="flex items-center gap-2 flex-wrap">
                  <Switch
                    checked={rule.enabled}
                    onCheckedChange={(checked) => handleUpdateRule(rule.id, { enabled: checked })}
                  />
                  <Input
                    value={rule.name}
                    onChange={(e) => handleUpdateRule(rule.id, { name: e.target.value })}
                    className="h-7 text-xs flex-1 min-w-[120px]"
                    style={{
                      backgroundColor: colors.bgSurface,
                      borderColor: colors.border,
                      color: colors.textPrimary,
                    }}
                  />
                  <Select
                    value={rule.kind}
                    onValueChange={(v) => handleUpdateRule(rule.id, { kind: v as TriggerKind })}
                  >
                    <SelectTrigger
                      className="h-7 w-28 text-xs"
                      style={{
                        backgroundColor: colors.bgSurface,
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
                      <SelectItem value="pattern">Pattern</SelectItem>
                      <SelectItem value="threshold">Threshold</SelectItem>
                    </SelectContent>
                  </Select>
                  <Select
                    value={rule.severity}
                    onValueChange={(v) =>
                      handleUpdateRule(rule.id, { severity: v as AlertSeverity })
                    }
                  >
                    <SelectTrigger
                      className="h-7 w-24 text-xs"
                      style={{
                        backgroundColor: colors.bgSurface,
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
                      <SelectItem value="info">Info</SelectItem>
                      <SelectItem value="warning">Warning</SelectItem>
                      <SelectItem value="critical">Critical</SelectItem>
                    </SelectContent>
                  </Select>
                  <Button
                    variant="ghost"
                    size="icon"
                    onClick={() => handleDeleteRule(rule.id)}
                    className="h-7 w-7"
                    style={{ color: colors.danger }}
                  >
                    <Trash2 size={12} />
                  </Button>
                </div>

                {rule.kind === 'pattern' ? (
                  <div className="flex items-center gap-2">
                    <Input
                      value={rule.pattern}
                      onChange={(e) => handleUpdateRule(rule.id, { pattern: e.target.value })}
                      placeholder="Keyword or regex"
                      className="h-7 font-mono text-xs flex-1"
                      style={{
                        backgroundColor: colors.bgSurface,
                        borderColor: colors.border,
                        color: colors.textPrimary,
                      }}
                    />
                    <div className="flex items-center gap-1.5 text-xs" style={{ color: colors.textSecondary }}>
                      <span>Regex</span>
                      <Switch
                        checked={rule.isRegex}
                        onCheckedChange={(v) => handleUpdateRule(rule.id, { isRegex: v })}
                      />
                    </div>
                  </div>
                ) : (
                  <div className="grid grid-cols-3 gap-2">
                    <Input
                      value={rule.fieldName}
                      onChange={(e) => handleUpdateRule(rule.id, { fieldName: e.target.value })}
                      placeholder="Field (e.g. temp)"
                      className="h-7 font-mono text-xs"
                      style={{
                        backgroundColor: colors.bgSurface,
                        borderColor: colors.border,
                        color: colors.textPrimary,
                      }}
                    />
                    <Select
                      value={rule.operator}
                      onValueChange={(v) =>
                        handleUpdateRule(rule.id, { operator: v as ThresholdOp })
                      }
                    >
                      <SelectTrigger
                        className="h-7 text-xs font-mono"
                        style={{
                          backgroundColor: colors.bgSurface,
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
                        {(['>', '>=', '<', '<=', '=='] as ThresholdOp[]).map((op) => (
                          <SelectItem key={op} value={op}>
                            {op}
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                    <Input
                      type="number"
                      step="any"
                      value={rule.threshold}
                      onChange={(e) =>
                        handleUpdateRule(rule.id, { threshold: Number(e.target.value) || 0 })
                      }
                      className="h-7 font-mono text-xs"
                      style={{
                        backgroundColor: colors.bgSurface,
                        borderColor: colors.border,
                        color: colors.textPrimary,
                      }}
                    />
                  </div>
                )}
              </div>
            ))}
          </CardContent>
        </Card>

        {/* Alert Event Log */}
        <Card
          className="lg:col-span-2 shadow-none"
          style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}
        >
          <CardHeader className="p-4 pb-3 flex flex-row items-center justify-between space-y-0">
            <CardTitle className="text-sm" style={{ color: colors.textPrimary }}>
              Alert History ({events.length})
            </CardTitle>
            {events.length > 0 && (
              <Button
                variant="ghost"
                size="sm"
                onClick={onClearEvents}
                className="h-7 text-xs"
                style={{ color: colors.textSecondary }}
              >
                Clear
              </Button>
            )}
          </CardHeader>
          <CardContent className="p-4 pt-0">
            <div className="space-y-2 max-h-72 overflow-y-auto pr-1">
              {events.length === 0 ? (
                <div className="text-xs py-8 text-center" style={{ color: colors.textTertiary }}>
                  No alerts fired yet.
                </div>
              ) : (
                events.map((ev) => (
                  <div
                    key={ev.id}
                    className="p-2.5 rounded-md border text-xs space-y-0.5"
                    style={{
                      backgroundColor: colors.bgInput,
                      borderColor: severityColor(ev.severity),
                    }}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span
                        className="font-semibold flex items-center gap-1"
                        style={{ color: severityColor(ev.severity) }}
                      >
                        {ev.severity === 'critical' ? (
                          <AlertOctagon size={12} />
                        ) : ev.severity === 'warning' ? (
                          <AlertTriangle size={12} />
                        ) : (
                          <Info size={12} />
                        )}
                        {ev.ruleName}
                      </span>
                      <span className="text-[10px] font-mono" style={{ color: colors.textTertiary }}>
                        {ev.timestamp}
                      </span>
                    </div>
                    <div className="font-mono text-[11px]" style={{ color: colors.textSecondary }}>
                      {ev.message}
                    </div>
                  </div>
                ))
              )}
            </div>
          </CardContent>
        </Card>
      </div>

      {/* Virtual Serial Port Pair & Loopback Tester */}
      <Card className="shadow-none" style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}>
        <CardHeader className="p-4 pb-3 flex flex-row items-center justify-between space-y-0 flex-wrap gap-2">
          <div>
            <CardTitle className="text-sm flex items-center gap-2" style={{ color: colors.textPrimary }}>
              <Cable size={15} style={{ color: colors.accent }} />
              Virtual Port Pair & Zero-Hardware Loopback Tester
            </CardTitle>
            <CardDescription className="text-xs mt-0.5" style={{ color: colors.textTertiary }}>
              Simulate a paired VCOM-A ↔ VCOM-B link locally or spin up native v2 virtual CAN / BLE loopback channels
            </CardDescription>
          </div>
          <div className="flex items-center gap-2">
            <Button
              variant="outline"
              size="sm"
              disabled={launching}
              onClick={() => handleLaunchVirtualTransport('can')}
              className="h-7 text-xs font-mono"
              style={{
                backgroundColor: colors.buttonSecondaryBg,
                borderColor: colors.border,
                color: colors.textPrimary,
              }}
            >
              <Play size={11} className="mr-1" />
              Open vcan0
            </Button>
            <Button
              variant="outline"
              size="sm"
              disabled={launching}
              onClick={() => handleLaunchVirtualTransport('ble')}
              className="h-7 text-xs font-mono"
              style={{
                backgroundColor: colors.buttonSecondaryBg,
                borderColor: colors.border,
                color: colors.textPrimary,
              }}
            >
              <Play size={11} className="mr-1" />
              Open vble:nus
            </Button>
          </div>
        </CardHeader>
        <CardContent className="p-4 pt-0 space-y-3">
          <div className="flex items-center gap-2 flex-wrap">
            <Label className="text-xs" style={{ color: colors.textSecondary }}>
              Peer Responder:
            </Label>
            <Select
              value={loopbackMode}
              onValueChange={(v) => setLoopbackMode(v as 'echo' | 'modbus' | 'telemetry')}
            >
              <SelectTrigger
                className="h-8 w-44 text-xs"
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
                <SelectItem value="echo">Local Echo</SelectItem>
                <SelectItem value="modbus">Modbus RTU Slave</SelectItem>
                <SelectItem value="telemetry">Telemetry Responder</SelectItem>
              </SelectContent>
            </Select>

            <Input
              value={txInput}
              onChange={(e) => setTxInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') handleLoopbackSend();
              }}
              placeholder="Transmit on VCOM-A..."
              className="h-8 font-mono text-xs flex-1 min-w-[180px]"
              style={{
                backgroundColor: colors.bgInput,
                borderColor: colors.border,
                color: colors.textPrimary,
              }}
            />

            <Button
              size="sm"
              onClick={handleLoopbackSend}
              style={{ backgroundColor: colors.accent, color: '#ffffff' }}
            >
              <Send size={12} className="mr-1.5" />
              Send Pair
            </Button>
          </div>

          <div
            className="max-h-44 overflow-y-auto rounded-md border divide-y font-mono text-xs"
            style={{ backgroundColor: colors.bgInput, borderColor: colors.borderLight }}
          >
            {loopbackLog.length === 0 ? (
              <div className="p-3 text-center" style={{ color: colors.textTertiary }}>
                Send a message on VCOM-A to see the paired VCOM-B response.
              </div>
            ) : (
              loopbackLog.map((m) => (
                <div
                  key={m.id}
                  className="px-3 py-1.5 flex items-center gap-3"
                  style={{ borderColor: colors.borderLight }}
                >
                  <span className="text-[10px]" style={{ color: colors.textTertiary }}>
                    {m.ts}
                  </span>
                  <span
                    className="font-semibold"
                    style={{ color: m.port === 'VCOM-A' ? colors.accent : colors.success }}
                  >
                    {m.port}
                  </span>
                  <span style={{ color: colors.textPrimary }}>{m.payload}</span>
                </div>
              ))
            )}
          </div>
        </CardContent>
      </Card>
    </div>
  );
};
