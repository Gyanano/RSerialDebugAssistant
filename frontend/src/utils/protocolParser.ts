//! Protocol Parser & Template Engine
//!
//! Supports built-in protocol templates (Modbus RTU, Modbus ASCII, Key=Value / FireWater)
//! as well as user-defined Custom Binary Frame schemas with multi-endian typed fields
//! and trailing checksum verification (XOR, ADD8, CRC-16/MODBUS).

export type ProtocolTemplateId =
  | 'key-value'
  | 'modbus-rtu'
  | 'modbus-ascii'
  | 'custom-binary';

export type BinaryFieldType = 'u8' | 'i8' | 'u16' | 'i16' | 'u32' | 'i32' | 'f32';
export type Endianness = 'le' | 'be';
export type FrameChecksumKind = 'none' | 'xor' | 'add8' | 'crc16_modbus';

export interface CustomBinaryField {
  id: string;
  name: string;
  type: BinaryFieldType;
  endian: Endianness;
  scale: number;
  bias: number;
  unit: string;
}

export interface CustomBinarySchema {
  headerHex: string;
  checksum: FrameChecksumKind;
  fields: CustomBinaryField[];
}

export interface ParsedField {
  name: string;
  value: number | string;
  numericValue?: number;
  unit?: string;
}

export interface ParsedFrameResult {
  template: ProtocolTemplateId;
  valid: boolean;
  checksumOk: boolean | null;
  summary: string;
  fields: ParsedField[];
  timestamp?: string;
  rawPreview: string;
}

export const DEFAULT_CUSTOM_SCHEMA: CustomBinarySchema = {
  headerHex: 'AA 55',
  checksum: 'crc16_modbus',
  fields: [
    { id: 'f1', name: 'temperature', type: 'i16', endian: 'le', scale: 0.01, bias: 0, unit: '°C' },
    { id: 'f2', name: 'humidity', type: 'u16', endian: 'le', scale: 0.01, bias: 0, unit: '%' },
    { id: 'f3', name: 'voltage', type: 'u16', endian: 'le', scale: 0.001, bias: 0, unit: 'V' },
  ],
};

export function parseHexString(hex: string): Uint8Array {
  const cleaned = hex.replace(/[^0-9a-fA-F]/g, '');
  if (cleaned.length < 2) return new Uint8Array(0);
  const len = Math.floor(cleaned.length / 2);
  const out = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    out[i] = parseInt(cleaned.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

export function bytesToHex(bytes: Uint8Array): string {
  return Array.from(bytes)
    .map((b) => b.toString(16).toUpperCase().padStart(2, '0'))
    .join(' ');
}

export function crc16Modbus(data: Uint8Array): number {
  let crc = 0xffff;
  for (let i = 0; i < data.length; i++) {
    crc ^= data[i];
    for (let bit = 0; bit < 8; bit++) {
      if ((crc & 1) !== 0) {
        crc = (crc >>> 1) ^ 0xa001;
      } else {
        crc >>>= 1;
      }
    }
  }
  return crc & 0xffff;
}

function fieldByteLength(type: BinaryFieldType): number {
  switch (type) {
    case 'u8':
    case 'i8':
      return 1;
    case 'u16':
    case 'i16':
      return 2;
    case 'u32':
    case 'i32':
    case 'f32':
      return 4;
  }
}

function parseKeyValueOrCsv(text: string): ParsedFrameResult {
  const fields: ParsedField[] = [];
  const kvRegex = /([a-zA-Z_][a-zA-Z0-9_.-]*)\s*[:=]\s*([-+]?\d*\.?\d+(?:[eE][-+]?\d+)?)/g;
  let match: RegExpExecArray | null;
  while ((match = kvRegex.exec(text)) !== null) {
    const num = Number(match[2]);
    if (Number.isFinite(num)) {
      fields.push({ name: match[1], value: num, numericValue: num });
    }
  }

  if (fields.length === 0) {
    // Fallback to FireWater / CSV numeric line: "12.3, 45.6, 78.9"
    const trimmed = text.trim();
    const parts = trimmed.split(/[,\t\s;]+/).filter(Boolean);
    const nums = parts.map((p) => Number(p));
    if (parts.length > 0 && nums.every((n) => Number.isFinite(n))) {
      nums.forEach((n, idx) => {
        fields.push({ name: `ch${idx + 1}`, value: n, numericValue: n });
      });
    }
  }

  return {
    template: 'key-value',
    valid: fields.length > 0,
    checksumOk: null,
    summary: fields.length > 0 ? `Extracted ${fields.length} telemetry field(s)` : 'No numeric fields matched',
    fields,
    rawPreview: text.trim().slice(0, 80),
  };
}

function parseModbusRtu(bytes: Uint8Array): ParsedFrameResult {
  if (bytes.length < 4) {
    return {
      template: 'modbus-rtu',
      valid: false,
      checksumOk: false,
      summary: 'Frame too short (< 4 bytes)',
      fields: [],
      rawPreview: bytesToHex(bytes),
    };
  }
  const payload = bytes.slice(0, bytes.length - 2);
  const expectedCrc = crc16Modbus(payload);
  const receivedCrc = bytes[bytes.length - 2] | (bytes[bytes.length - 1] << 8);
  const checksumOk = expectedCrc === receivedCrc;

  const slaveId = bytes[0];
  const funcCode = bytes[1];
  const fields: ParsedField[] = [
    { name: 'slave_id', value: slaveId, numericValue: slaveId },
    { name: 'function_code', value: `0x${funcCode.toString(16).toUpperCase().padStart(2, '0')}`, numericValue: funcCode },
  ];

  if (funcCode & 0x80) {
    const errCode = bytes[2];
    fields.push({ name: 'exception_code', value: errCode, numericValue: errCode });
  } else if ((funcCode === 0x03 || funcCode === 0x04) && bytes.length >= 5) {
    const byteCount = bytes[2];
    fields.push({ name: 'byte_count', value: byteCount, numericValue: byteCount });
    const regCount = Math.min(Math.floor(byteCount / 2), Math.floor((bytes.length - 5) / 2));
    for (let i = 0; i < regCount; i++) {
      const regVal = (bytes[3 + i * 2] << 8) | bytes[4 + i * 2];
      fields.push({ name: `reg_${i}`, value: regVal, numericValue: regVal });
    }
  } else if ((funcCode === 0x06 || funcCode === 0x05) && bytes.length >= 8) {
    const addr = (bytes[2] << 8) | bytes[3];
    const val = (bytes[4] << 8) | bytes[5];
    fields.push({ name: 'address', value: addr, numericValue: addr });
    fields.push({ name: 'value', value: val, numericValue: val });
  }

  return {
    template: 'modbus-rtu',
    valid: true,
    checksumOk,
    summary: `Slave #${slaveId} · FC 0x${funcCode.toString(16).toUpperCase().padStart(2, '0')} · CRC ${checksumOk ? 'OK' : 'FAIL'}`,
    fields,
    rawPreview: bytesToHex(bytes),
  };
}

function parseModbusAscii(text: string): ParsedFrameResult {
  const trimmed = text.trim();
  if (!trimmed.startsWith(':') || trimmed.length < 9) {
    return {
      template: 'modbus-ascii',
      valid: false,
      checksumOk: false,
      summary: 'Expected ":" prefix and at least 4 hex bytes',
      fields: [],
      rawPreview: trimmed.slice(0, 80),
    };
  }
  const bytes = parseHexString(trimmed.slice(1));
  if (bytes.length < 3) {
    return {
      template: 'modbus-ascii',
      valid: false,
      checksumOk: false,
      summary: 'Invalid ASCII hex payload',
      fields: [],
      rawPreview: trimmed.slice(0, 80),
    };
  }
  let sum = 0;
  for (let i = 0; i < bytes.length - 1; i++) sum = (sum + bytes[i]) & 0xff;
  const expectedLrc = (-sum) & 0xff;
  const receivedLrc = bytes[bytes.length - 1];
  const checksumOk = expectedLrc === receivedLrc;

  const slaveId = bytes[0];
  const funcCode = bytes[1];
  const fields: ParsedField[] = [
    { name: 'slave_id', value: slaveId, numericValue: slaveId },
    { name: 'function_code', value: `0x${funcCode.toString(16).toUpperCase().padStart(2, '0')}`, numericValue: funcCode },
    { name: 'lrc', value: `0x${receivedLrc.toString(16).toUpperCase().padStart(2, '0')}` },
  ];

  return {
    template: 'modbus-ascii',
    valid: true,
    checksumOk,
    summary: `ASCII Slave #${slaveId} · FC 0x${funcCode.toString(16).toUpperCase().padStart(2, '0')} · LRC ${checksumOk ? 'OK' : 'FAIL'}`,
    fields,
    rawPreview: trimmed.slice(0, 80),
  };
}

function parseCustomBinary(bytes: Uint8Array, schema: CustomBinarySchema): ParsedFrameResult {
  const header = parseHexString(schema.headerHex);
  const checksumLen =
    schema.checksum === 'none' ? 0 : schema.checksum === 'crc16_modbus' ? 2 : 1;
  const fieldsLen = schema.fields.reduce((acc, f) => acc + fieldByteLength(f.type), 0);
  const minLen = header.length + fieldsLen + checksumLen;

  if (bytes.length < minLen) {
    return {
      template: 'custom-binary',
      valid: false,
      checksumOk: null,
      summary: `Frame too short (${bytes.length}/${minLen} bytes)`,
      fields: [],
      rawPreview: bytesToHex(bytes),
    };
  }

  // Locate header magic
  let start = 0;
  if (header.length > 0) {
    start = -1;
    for (let i = 0; i <= bytes.length - minLen; i++) {
      let ok = true;
      for (let j = 0; j < header.length; j++) {
        if (bytes[i + j] !== header[j]) {
          ok = false;
          break;
        }
      }
      if (ok) {
        start = i;
        break;
      }
    }
    if (start < 0) {
      return {
        template: 'custom-binary',
        valid: false,
        checksumOk: null,
        summary: `Header "${schema.headerHex}" not found`,
        fields: [],
        rawPreview: bytesToHex(bytes),
      };
    }
  }

  const frame = bytes.slice(start, start + minLen);
  const body = frame.slice(0, frame.length - checksumLen);

  let checksumOk: boolean | null = null;
  if (schema.checksum === 'xor') {
    let x = 0;
    for (let i = 0; i < body.length; i++) x ^= body[i];
    checksumOk = x === frame[frame.length - 1];
  } else if (schema.checksum === 'add8') {
    let s = 0;
    for (let i = 0; i < body.length; i++) s = (s + body[i]) & 0xff;
    checksumOk = s === frame[frame.length - 1];
  } else if (schema.checksum === 'crc16_modbus') {
    const calc = crc16Modbus(body);
    const recv = frame[frame.length - 2] | (frame[frame.length - 1] << 8);
    checksumOk = calc === recv;
  }

  const view = new DataView(frame.buffer, frame.byteOffset, frame.byteLength);
  let offset = header.length;
  const fields: ParsedField[] = [];

  for (const field of schema.fields) {
    const le = field.endian === 'le';
    let raw = 0;
    switch (field.type) {
      case 'u8':
        raw = view.getUint8(offset);
        break;
      case 'i8':
        raw = view.getInt8(offset);
        break;
      case 'u16':
        raw = view.getUint16(offset, le);
        break;
      case 'i16':
        raw = view.getInt16(offset, le);
        break;
      case 'u32':
        raw = view.getUint32(offset, le);
        break;
      case 'i32':
        raw = view.getInt32(offset, le);
        break;
      case 'f32':
        raw = view.getFloat32(offset, le);
        break;
    }
    offset += fieldByteLength(field.type);
    const scaled = Number((raw * field.scale + field.bias).toFixed(4));
    fields.push({
      name: field.name,
      value: scaled,
      numericValue: scaled,
      unit: field.unit || undefined,
    });
  }

  return {
    template: 'custom-binary',
    valid: true,
    checksumOk,
    summary: `Parsed ${fields.length} field(s)${
      checksumOk === null ? '' : checksumOk ? ' · Checksum OK' : ' · Checksum FAIL'
    }`,
    fields,
    rawPreview: bytesToHex(frame),
  };
}

export function parseFrame(
  template: ProtocolTemplateId,
  input: { text: string; rawBytes?: number[] },
  customSchema: CustomBinarySchema
): ParsedFrameResult {
  if (template === 'key-value') {
    return parseKeyValueOrCsv(input.text);
  }
  if (template === 'modbus-ascii') {
    return parseModbusAscii(input.text);
  }
  const bytes =
    input.rawBytes && input.rawBytes.length > 0
      ? new Uint8Array(input.rawBytes)
      : parseHexString(input.text);
  if (template === 'modbus-rtu') {
    return parseModbusRtu(bytes);
  }
  return parseCustomBinary(bytes, customSchema);
}
