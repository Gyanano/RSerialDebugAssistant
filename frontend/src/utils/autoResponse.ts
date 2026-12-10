//! Auto-Response Rule Engine
//!
//! Matches incoming RX frames by substring, regular expression, or hex bytes,
//! and returns the configured reply payload respecting per-rule cooldowns.

import { LineEnding } from '../types';
import { bytesToHex, parseHexString } from './protocolParser';

export type AutoResponseMatchMode = 'contains' | 'regex' | 'hex';
export type AutoResponseReplyFormat = 'Text' | 'Hex';

export interface AutoResponseRule {
  id: string;
  name: string;
  enabled: boolean;
  matchMode: AutoResponseMatchMode;
  pattern: string;
  replyFormat: AutoResponseReplyFormat;
  replyContent: string;
  lineEnding: LineEnding;
  cooldownMs: number;
  hitCount: number;
  lastTriggeredAt?: number;
}

export const AUTO_RESPONSE_STORAGE_KEY = 'rserial_auto_response_rules_v1';

export const DEFAULT_AUTO_RESPONSE_RULES: AutoResponseRule[] = [
  {
    id: 'rule-ping-pong',
    name: 'Heartbeat PING → PONG',
    enabled: false,
    matchMode: 'contains',
    pattern: 'PING',
    replyFormat: 'Text',
    replyContent: 'PONG',
    lineEnding: '\\r\\n',
    cooldownMs: 250,
    hitCount: 0,
  },
  {
    id: 'rule-at-ok',
    name: 'AT Probe → OK',
    enabled: false,
    matchMode: 'regex',
    pattern: '^AT\\b',
    replyFormat: 'Text',
    replyContent: 'OK',
    lineEnding: '\\r\\n',
    cooldownMs: 200,
    hitCount: 0,
  },
];

export function loadAutoResponseRules(): AutoResponseRule[] {
  try {
    const raw = localStorage.getItem(AUTO_RESPONSE_STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed)) return parsed as AutoResponseRule[];
    }
  } catch {
    // ignore storage errors
  }
  return DEFAULT_AUTO_RESPONSE_RULES;
}

export function saveAutoResponseRules(rules: AutoResponseRule[]): void {
  try {
    localStorage.setItem(AUTO_RESPONSE_STORAGE_KEY, JSON.stringify(rules));
  } catch {
    // ignore storage errors
  }
}

export function matchesAutoResponseRule(
  rule: AutoResponseRule,
  text: string,
  rawBytes?: number[]
): boolean {
  if (!rule.enabled || !rule.pattern.trim()) return false;
  if (rule.matchMode === 'contains') {
    return text.includes(rule.pattern);
  }
  if (rule.matchMode === 'regex') {
    try {
      return new RegExp(rule.pattern).test(text);
    } catch {
      return false;
    }
  }
  // hex mode
  const needle = bytesToHex(parseHexString(rule.pattern));
  if (!needle) return false;
  const hay =
    rawBytes && rawBytes.length > 0
      ? bytesToHex(new Uint8Array(rawBytes))
      : bytesToHex(parseHexString(text));
  return hay.includes(needle);
}

export function applyLineEnding(text: string, lineEnding: LineEnding): string {
  switch (lineEnding) {
    case '\\r':
      return `${text}\r`;
    case '\\n':
      return `${text}\n`;
    case '\\r\\n':
      return `${text}\r\n`;
    default:
      return text;
  }
}
