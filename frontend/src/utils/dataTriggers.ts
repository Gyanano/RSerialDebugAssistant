//! Data Triggers & Alerts Engine
//!
//! Evaluates incoming RX frames and Protocol-Parser-extracted numeric fields
//! against pattern rules (contains/regex) and numeric threshold rules (>, >=, <, <=, ==).

import { ParsedField } from './protocolParser';

export type TriggerKind = 'pattern' | 'threshold';
export type ThresholdOp = '>' | '>=' | '<' | '<=' | '==';
export type AlertSeverity = 'info' | 'warning' | 'critical';

export interface DataTriggerRule {
  id: string;
  name: string;
  enabled: boolean;
  kind: TriggerKind;
  // Pattern mode
  pattern: string;
  isRegex: boolean;
  // Threshold mode
  fieldName: string;
  operator: ThresholdOp;
  threshold: number;
  severity: AlertSeverity;
  cooldownMs: number;
  lastTriggeredAt?: number;
}

export interface TriggerEvent {
  id: string;
  ruleId: string;
  ruleName: string;
  severity: AlertSeverity;
  message: string;
  timestamp: string;
}

export const TRIGGERS_STORAGE_KEY = 'rserial_data_triggers_v1';

export const DEFAULT_TRIGGER_RULES: DataTriggerRule[] = [
  {
    id: 'trig-err',
    name: 'Firmware Fault Keyword',
    enabled: true,
    kind: 'pattern',
    pattern: 'ERROR|FAULT|PANIC',
    isRegex: true,
    fieldName: '',
    operator: '>',
    threshold: 0,
    severity: 'critical',
    cooldownMs: 1000,
  },
  {
    id: 'trig-temp',
    name: 'Over-Temperature Guard',
    enabled: true,
    kind: 'threshold',
    pattern: '',
    isRegex: false,
    fieldName: 'temp',
    operator: '>',
    threshold: 65,
    severity: 'warning',
    cooldownMs: 1500,
  },
];

export function loadTriggerRules(): DataTriggerRule[] {
  try {
    const raw = localStorage.getItem(TRIGGERS_STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed)) return parsed as DataTriggerRule[];
    }
  } catch {
    // ignore
  }
  return DEFAULT_TRIGGER_RULES;
}

export function saveTriggerRules(rules: DataTriggerRule[]): void {
  try {
    localStorage.setItem(TRIGGERS_STORAGE_KEY, JSON.stringify(rules));
  } catch {
    // ignore
  }
}

function compareThreshold(value: number, op: ThresholdOp, target: number): boolean {
  switch (op) {
    case '>':
      return value > target;
    case '>=':
      return value >= target;
    case '<':
      return value < target;
    case '<=':
      return value <= target;
    case '==':
      return Math.abs(value - target) < 1e-6;
  }
}

export function evaluateTriggerRule(
  rule: DataTriggerRule,
  text: string,
  fields: ParsedField[]
): string | null {
  if (!rule.enabled) return null;
  if (rule.kind === 'pattern') {
    if (!rule.pattern.trim()) return null;
    if (rule.isRegex) {
      try {
        if (new RegExp(rule.pattern).test(text)) {
          return `Pattern /${rule.pattern}/ matched: "${text.trim().slice(0, 60)}"`;
        }
      } catch {
        return null;
      }
    } else if (text.includes(rule.pattern)) {
      return `Keyword "${rule.pattern}" matched: "${text.trim().slice(0, 60)}"`;
    }
    return null;
  }

  // Threshold mode
  const targetName = rule.fieldName.trim();
  if (!targetName) return null;
  const field = fields.find((f) => f.name === targetName);
  if (!field || typeof field.numericValue !== 'number') return null;
  if (compareThreshold(field.numericValue, rule.operator, rule.threshold)) {
    return `${targetName} = ${field.numericValue} (${rule.operator} ${rule.threshold})`;
  }
  return null;
}
