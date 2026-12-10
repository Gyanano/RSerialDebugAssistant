import React, { useMemo, useState } from 'react';
import {
  FileCode2,
  Play,
  Plus,
  Trash2,
  Zap,
  CheckCircle2,
  XCircle,
} from 'lucide-react';
import { useTheme } from '../../contexts/ThemeContext';
import { LogEntry, LineEnding } from '../../types';
import {
  BinaryFieldType,
  CustomBinaryField,
  CustomBinarySchema,
  Endianness,
  FrameChecksumKind,
  parseFrame,
  ParsedFrameResult,
  ProtocolTemplateId,
} from '../../utils/protocolParser';
import {
  AutoResponseMatchMode,
  AutoResponseReplyFormat,
  AutoResponseRule,
} from '../../utils/autoResponse';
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

interface ProtocolWorkspaceProps {
  logs: LogEntry[];
  template: ProtocolTemplateId;
  onTemplateChange: (t: ProtocolTemplateId) => void;
  customSchema: CustomBinarySchema;
  onCustomSchemaChange: (s: CustomBinarySchema) => void;
  autoResponseEnabled: boolean;
  onAutoResponseEnabledChange: (enabled: boolean) => void;
  autoResponseRules: AutoResponseRule[];
  onAutoResponseRulesChange: (rules: AutoResponseRule[]) => void;
  isConnected: boolean;
}

const TEMPLATE_SAMPLES: Record<ProtocolTemplateId, string> = {
  'key-value': 'temp=24.85, hum=58.2, vbat=3.74',
  'modbus-rtu': '01 03 04 00 17 00 2A 3B F1',
  'modbus-ascii': ':010300000002FA',
  'custom-binary': 'AA 55 88 09 A0 16 98 0E 63 22',
};

export const ProtocolWorkspace: React.FC<ProtocolWorkspaceProps> = ({
  logs,
  template,
  onTemplateChange,
  customSchema,
  onCustomSchemaChange,
  autoResponseEnabled,
  onAutoResponseEnabledChange,
  autoResponseRules,
  onAutoResponseRulesChange,
  isConnected,
}) => {
  const { colors } = useTheme();
  const [sampleInput, setSampleInput] = useState<string>(TEMPLATE_SAMPLES[template]);
  const [manualResult, setManualResult] = useState<ParsedFrameResult | null>(null);

  // Live parsed frames from the latest 30 RX logs
  const liveParsedFrames = useMemo(() => {
    const rxLogs = logs.filter((l) => l.direction === 'Received').slice(-30).reverse();
    return rxLogs
      .map((entry) => ({
        ...parseFrame(
          template,
          { text: entry.display_text, rawBytes: entry.data },
          customSchema
        ),
        timestamp: entry.timestamp,
      }))
      .filter((r) => r.valid);
  }, [logs, template, customSchema]);

  const handleTemplateSelect = (next: ProtocolTemplateId) => {
    onTemplateChange(next);
    setSampleInput(TEMPLATE_SAMPLES[next]);
    setManualResult(null);
  };

  const handleTestParse = () => {
    const res = parseFrame(template, { text: sampleInput }, customSchema);
    setManualResult(res);
    if (res.valid) {
      toast.success(res.summary);
    } else {
      toast.warning(res.summary);
    }
  };

  const handleAddField = () => {
    const nextField: CustomBinaryField = {
      id: `f-${Date.now()}`,
      name: `field_${customSchema.fields.length + 1}`,
      type: 'u16',
      endian: 'le',
      scale: 1,
      bias: 0,
      unit: '',
    };
    onCustomSchemaChange({
      ...customSchema,
      fields: [...customSchema.fields, nextField],
    });
  };

  const handleUpdateField = (id: string, patch: Partial<CustomBinaryField>) => {
    onCustomSchemaChange({
      ...customSchema,
      fields: customSchema.fields.map((f) => (f.id === id ? { ...f, ...patch } : f)),
    });
  };

  const handleRemoveField = (id: string) => {
    onCustomSchemaChange({
      ...customSchema,
      fields: customSchema.fields.filter((f) => f.id !== id),
    });
  };

  const handleAddRule = () => {
    const rule: AutoResponseRule = {
      id: `rule-${Date.now()}`,
      name: `Rule ${autoResponseRules.length + 1}`,
      enabled: true,
      matchMode: 'contains',
      pattern: 'HELLO',
      replyFormat: 'Text',
      replyContent: 'ACK',
      lineEnding: '\\r\\n',
      cooldownMs: 300,
      hitCount: 0,
    };
    onAutoResponseRulesChange([...autoResponseRules, rule]);
  };

  const handleUpdateRule = (id: string, patch: Partial<AutoResponseRule>) => {
    onAutoResponseRulesChange(
      autoResponseRules.map((r) => (r.id === id ? { ...r, ...patch } : r))
    );
  };

  const handleDeleteRule = (id: string) => {
    onAutoResponseRulesChange(autoResponseRules.filter((r) => r.id !== id));
  };

  const latestDisplay = manualResult ?? liveParsedFrames[0] ?? null;

  return (
    <div className="flex-1 overflow-y-auto p-6 space-y-5">
      {/* Header */}
      <div className="flex items-center justify-between gap-4 flex-wrap">
        <div>
          <h2 className="text-lg font-semibold flex items-center gap-2" style={{ color: colors.textPrimary }}>
            <FileCode2 size={18} style={{ color: colors.accent }} />
            Protocol Parser & Auto-Response Studio
          </h2>
          <p className="text-xs mt-0.5" style={{ color: colors.textSecondary }}>
            Decode Modbus RTU/ASCII, Key=Value telemetry, or Custom Binary Frames in real time, and automate replies.
          </p>
        </div>

        <div className="flex items-center gap-3">
          <div className="flex items-center gap-2 text-xs" style={{ color: colors.textSecondary }}>
            <Zap size={14} style={{ color: autoResponseEnabled ? colors.success : colors.textTertiary }} />
            <span>Auto-Response</span>
            <Switch
              checked={autoResponseEnabled}
              onCheckedChange={onAutoResponseEnabledChange}
            />
          </div>
        </div>
      </div>

      {/* Top Grid: Protocol Template + Live Field Extraction */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-5">
        {/* Left: Template Selector & Schema Builder */}
        <Card className="shadow-none" style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}>
          <CardHeader className="p-4 pb-3">
            <CardTitle className="text-sm" style={{ color: colors.textPrimary }}>
              Protocol Template & Frame Definition
            </CardTitle>
            <CardDescription className="text-xs" style={{ color: colors.textTertiary }}>
              Active parser feeds both the extraction table and real-time Waveform Plotter
            </CardDescription>
          </CardHeader>
          <CardContent className="p-4 pt-0 space-y-4">
            <div className="space-y-1.5">
              <Label className="text-xs" style={{ color: colors.textSecondary }}>
                Template
              </Label>
              <Select
                value={template}
                onValueChange={(v) => handleTemplateSelect(v as ProtocolTemplateId)}
              >
                <SelectTrigger
                  className="h-8 text-xs"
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
                  <SelectItem value="key-value">Key=Value / FireWater CSV</SelectItem>
                  <SelectItem value="modbus-rtu">Modbus RTU (Binary + CRC-16)</SelectItem>
                  <SelectItem value="modbus-ascii">Modbus ASCII (:Hex + LRC)</SelectItem>
                  <SelectItem value="custom-binary">Custom Binary Frame</SelectItem>
                </SelectContent>
              </Select>
            </div>

            {template === 'custom-binary' && (
              <div className="space-y-3 pt-1">
                <div className="grid grid-cols-2 gap-3">
                  <div className="space-y-1">
                    <Label className="text-xs" style={{ color: colors.textSecondary }}>
                      Header Magic (Hex)
                    </Label>
                    <Input
                      value={customSchema.headerHex}
                      onChange={(e) =>
                        onCustomSchemaChange({ ...customSchema, headerHex: e.target.value })
                      }
                      className="h-8 font-mono text-xs"
                      style={{
                        backgroundColor: colors.bgInput,
                        borderColor: colors.border,
                        color: colors.textPrimary,
                      }}
                    />
                  </div>
                  <div className="space-y-1">
                    <Label className="text-xs" style={{ color: colors.textSecondary }}>
                      Trailing Checksum
                    </Label>
                    <Select
                      value={customSchema.checksum}
                      onValueChange={(v) =>
                        onCustomSchemaChange({
                          ...customSchema,
                          checksum: v as FrameChecksumKind,
                        })
                      }
                    >
                      <SelectTrigger
                        className="h-8 text-xs"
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
                        <SelectItem value="none">None</SelectItem>
                        <SelectItem value="xor">XOR8</SelectItem>
                        <SelectItem value="add8">ADD8</SelectItem>
                        <SelectItem value="crc16_modbus">CRC-16/MODBUS</SelectItem>
                      </SelectContent>
                    </Select>
                  </div>
                </div>

                <div className="space-y-2">
                  <div className="flex items-center justify-between">
                    <Label className="text-xs" style={{ color: colors.textSecondary }}>
                      Payload Fields ({customSchema.fields.length})
                    </Label>
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={handleAddField}
                      className="h-7 text-xs"
                      style={{
                        backgroundColor: colors.buttonSecondaryBg,
                        borderColor: colors.border,
                        color: colors.textPrimary,
                      }}
                    >
                      <Plus size={12} className="mr-1" />
                      Add Field
                    </Button>
                  </div>

                  <div className="space-y-2 max-h-44 overflow-y-auto pr-1">
                    {customSchema.fields.map((field) => (
                      <div
                        key={field.id}
                        className="grid grid-cols-12 gap-1.5 items-center p-2 rounded-md border"
                        style={{
                          backgroundColor: colors.bgInput,
                          borderColor: colors.borderLight,
                        }}
                      >
                        <Input
                          value={field.name}
                          onChange={(e) => handleUpdateField(field.id, { name: e.target.value })}
                          placeholder="name"
                          className="col-span-3 h-7 text-xs font-mono"
                          style={{
                            backgroundColor: colors.bgSurface,
                            borderColor: colors.border,
                            color: colors.textPrimary,
                          }}
                        />
                        <Select
                          value={field.type}
                          onValueChange={(v) =>
                            handleUpdateField(field.id, { type: v as BinaryFieldType })
                          }
                        >
                          <SelectTrigger
                            className="col-span-2 h-7 text-xs font-mono"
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
                            {(['u8', 'i8', 'u16', 'i16', 'u32', 'i32', 'f32'] as BinaryFieldType[]).map(
                              (t) => (
                                <SelectItem key={t} value={t}>
                                  {t}
                                </SelectItem>
                              )
                            )}
                          </SelectContent>
                        </Select>
                        <Select
                          value={field.endian}
                          onValueChange={(v) =>
                            handleUpdateField(field.id, { endian: v as Endianness })
                          }
                        >
                          <SelectTrigger
                            className="col-span-2 h-7 text-xs font-mono"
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
                            <SelectItem value="le">LE</SelectItem>
                            <SelectItem value="be">BE</SelectItem>
                          </SelectContent>
                        </Select>
                        <Input
                          type="number"
                          step="any"
                          value={field.scale}
                          onChange={(e) =>
                            handleUpdateField(field.id, { scale: Number(e.target.value) || 1 })
                          }
                          title="Scale multiplier"
                          className="col-span-2 h-7 text-xs font-mono"
                          style={{
                            backgroundColor: colors.bgSurface,
                            borderColor: colors.border,
                            color: colors.textPrimary,
                          }}
                        />
                        <Input
                          value={field.unit}
                          onChange={(e) => handleUpdateField(field.id, { unit: e.target.value })}
                          placeholder="unit"
                          className="col-span-2 h-7 text-xs"
                          style={{
                            backgroundColor: colors.bgSurface,
                            borderColor: colors.border,
                            color: colors.textPrimary,
                          }}
                        />
                        <Button
                          variant="ghost"
                          size="icon"
                          onClick={() => handleRemoveField(field.id)}
                          className="col-span-1 h-7 w-7"
                          style={{ color: colors.danger }}
                        >
                          <Trash2 size={12} />
                        </Button>
                      </div>
                    ))}
                  </div>
                </div>
              </div>
            )}

            {/* Interactive Test Bench */}
            <div className="space-y-1.5 pt-2 border-t" style={{ borderColor: colors.borderLight }}>
              <Label className="text-xs" style={{ color: colors.textSecondary }}>
                Frame Test Bench (Hex or Text)
              </Label>
              <div className="flex gap-2">
                <Input
                  value={sampleInput}
                  onChange={(e) => setSampleInput(e.target.value)}
                  className="h-8 font-mono text-xs flex-1"
                  style={{
                    backgroundColor: colors.bgInput,
                    borderColor: colors.border,
                    color: colors.textPrimary,
                  }}
                />
                <Button
                  size="sm"
                  onClick={handleTestParse}
                  style={{ backgroundColor: colors.accent, color: '#ffffff' }}
                >
                  <Play size={12} className="mr-1" />
                  Decode
                </Button>
              </div>
            </div>
          </CardContent>
        </Card>

        {/* Right: Extracted Fields Output */}
        <Card className="shadow-none" style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}>
          <CardHeader className="p-4 pb-3 flex flex-row items-center justify-between space-y-0">
            <div>
              <CardTitle className="text-sm" style={{ color: colors.textPrimary }}>
                Extracted Data Fields
              </CardTitle>
              <CardDescription className="text-xs mt-0.5" style={{ color: colors.textTertiary }}>
                {liveParsedFrames.length > 0
                  ? `${liveParsedFrames.length} live RX frame(s) decoded`
                  : 'Decode a test frame or connect a port to inspect live fields'}
              </CardDescription>
            </div>
            {latestDisplay && latestDisplay.checksumOk !== null && (
              <span
                className="flex items-center gap-1 text-xs font-mono px-2 py-0.5 rounded"
                style={{
                  backgroundColor: colors.bgInput,
                  color: latestDisplay.checksumOk ? colors.success : colors.danger,
                }}
              >
                {latestDisplay.checksumOk ? <CheckCircle2 size={12} /> : <XCircle size={12} />}
                {latestDisplay.checksumOk ? 'Checksum OK' : 'Checksum FAIL'}
              </span>
            )}
          </CardHeader>
          <CardContent className="p-4 pt-0 space-y-3">
            {!latestDisplay || latestDisplay.fields.length === 0 ? (
              <div className="text-xs py-8 text-center" style={{ color: colors.textTertiary }}>
                No decoded fields yet. Click <strong>Decode</strong> on the test bench to verify your schema.
              </div>
            ) : (
              <>
                <div className="text-xs font-mono truncate" style={{ color: colors.textSecondary }}>
                  {latestDisplay.summary} · Raw: {latestDisplay.rawPreview}
                </div>
                <div className="grid grid-cols-2 sm:grid-cols-3 gap-2.5">
                  {latestDisplay.fields.map((f, idx) => (
                    <div
                      key={`${f.name}-${idx}`}
                      className="p-3 rounded-lg border"
                      style={{
                        backgroundColor: colors.bgInput,
                        borderColor: colors.borderLight,
                      }}
                    >
                      <div className="text-[11px] font-mono truncate" style={{ color: colors.textTertiary }}>
                        {f.name}
                      </div>
                      <div className="text-base font-bold font-mono mt-1" style={{ color: colors.textPrimary }}>
                        {String(f.value)}
                        {f.unit && (
                          <span className="text-xs font-normal ml-1" style={{ color: colors.textSecondary }}>
                            {f.unit}
                          </span>
                        )}
                      </div>
                    </div>
                  ))}
                </div>
              </>
            )}
          </CardContent>
        </Card>
      </div>

      {/* Bottom: Auto-Response Rules Engine */}
      <Card className="shadow-none" style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}>
        <CardHeader className="p-4 pb-3 flex flex-row items-center justify-between space-y-0">
          <div>
            <CardTitle className="text-sm flex items-center gap-2" style={{ color: colors.textPrimary }}>
              <Zap size={15} style={{ color: colors.accent }} />
              Auto-Response Rules ({autoResponseRules.length})
            </CardTitle>
            <CardDescription className="text-xs mt-0.5" style={{ color: colors.textTertiary }}>
              Automatically reply when incoming RX data matches a pattern
              {!isConnected ? ' (connect a serial port to transmit replies)' : ''}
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
            Add Rule
          </Button>
        </CardHeader>
        <CardContent className="p-4 pt-0 space-y-2.5">
          {autoResponseRules.map((rule) => (
            <div
              key={rule.id}
              className="p-3 rounded-lg border grid grid-cols-1 md:grid-cols-12 gap-2 items-center"
              style={{
                backgroundColor: colors.bgInput,
                borderColor: rule.enabled ? colors.accent : colors.borderLight,
              }}
            >
              <div className="md:col-span-2 flex items-center gap-2">
                <Switch
                  checked={rule.enabled}
                  onCheckedChange={(checked) => handleUpdateRule(rule.id, { enabled: checked })}
                />
                <Input
                  value={rule.name}
                  onChange={(e) => handleUpdateRule(rule.id, { name: e.target.value })}
                  className="h-7 text-xs"
                  style={{
                    backgroundColor: colors.bgSurface,
                    borderColor: colors.border,
                    color: colors.textPrimary,
                  }}
                />
              </div>

              <Select
                value={rule.matchMode}
                onValueChange={(v) =>
                  handleUpdateRule(rule.id, { matchMode: v as AutoResponseMatchMode })
                }
              >
                <SelectTrigger
                  className="md:col-span-2 h-7 text-xs"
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
                  <SelectItem value="contains">Contains</SelectItem>
                  <SelectItem value="regex">Regex</SelectItem>
                  <SelectItem value="hex">Hex Bytes</SelectItem>
                </SelectContent>
              </Select>

              <Input
                value={rule.pattern}
                onChange={(e) => handleUpdateRule(rule.id, { pattern: e.target.value })}
                placeholder="Match pattern"
                className="md:col-span-2 h-7 font-mono text-xs"
                style={{
                  backgroundColor: colors.bgSurface,
                  borderColor: colors.border,
                  color: colors.textPrimary,
                }}
              />

              <Select
                value={rule.replyFormat}
                onValueChange={(v) =>
                  handleUpdateRule(rule.id, { replyFormat: v as AutoResponseReplyFormat })
                }
              >
                <SelectTrigger
                  className="md:col-span-1 h-7 text-xs"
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
                  <SelectItem value="Text">Text</SelectItem>
                  <SelectItem value="Hex">Hex</SelectItem>
                </SelectContent>
              </Select>

              <Input
                value={rule.replyContent}
                onChange={(e) => handleUpdateRule(rule.id, { replyContent: e.target.value })}
                placeholder="Reply payload"
                className="md:col-span-2 h-7 font-mono text-xs"
                style={{
                  backgroundColor: colors.bgSurface,
                  borderColor: colors.border,
                  color: colors.textPrimary,
                }}
              />

              <Select
                value={rule.lineEnding}
                onValueChange={(v) =>
                  handleUpdateRule(rule.id, { lineEnding: v as LineEnding })
                }
              >
                <SelectTrigger
                  className="md:col-span-1 h-7 text-xs"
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
                  <SelectItem value="None">None</SelectItem>
                  <SelectItem value="\r">\r</SelectItem>
                  <SelectItem value="\n">\n</SelectItem>
                  <SelectItem value="\r\n">\r\n</SelectItem>
                </SelectContent>
              </Select>

              <div className="md:col-span-2 flex items-center justify-end gap-2">
                <span className="text-[11px] font-mono" style={{ color: colors.textTertiary }}>
                  hits: {rule.hitCount}
                </span>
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
            </div>
          ))}
        </CardContent>
      </Card>
    </div>
  );
};
