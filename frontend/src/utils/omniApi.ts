import { invoke } from '@tauri-apps/api/core';

export interface TransportKindInfo {
  kind: string;
  is_message_oriented: boolean;
  max_mtu: number;
  supports_flow_signals: boolean;
  config_schema: Record<string, unknown>;
}

export interface EndpointDescriptor {
  channel_id: string;
  transport_kind: string;
  display_name: string;
  description?: string | null;
  metadata: Record<string, unknown>;
}

export interface L0ChangeProposal {
  proposal_id: string;
  base_policy_version: number;
  target_rule_id: string;
  proposed_rule: Record<string, unknown> | null;
  semantic_direction: 'add' | 'tighten' | 'relax' | 'remove';
  content_digest: string;
  rationale: string;
  evidence_refs: string[];
}

export interface SafetyStateSummary {
  policy_version: number;
  state_epoch: number;
  l0_rules: Record<string, unknown>[];
  l1_rules: Record<string, unknown>[];
  l2_rules: Record<string, unknown>[];
  pending_l0_proposals: L0ChangeProposal[];
}

export interface HumanApproval {
  proposal_id: string;
  expected_policy_version: number;
  expected_content_digest: string;
  approver: string;
  confirmed_high_risk: boolean;
  signature: string;
}

export interface BlackboxSnapshot {
  reason: string;
  frozen_at_wall: string;
  dropped_frames: number;
  frames: {
    channel_id: string;
    session: number;
    seq: number;
    dir: 'tx' | 'rx';
    t_mono_ns: number;
    t_wall: string;
    payload_hex: string;
    payload_len: number;
  }[];
}

export const omniApi = {
  listTransports: () => invoke<TransportKindInfo[]>('omni_list_transports'),
  discoverEndpoints: (kind: string) =>
    invoke<EndpointDescriptor[]>('omni_discover_endpoints', { kind }),
  openChannel: (kind: string, channelId: string, config: Record<string, unknown>) =>
    invoke<void>('omni_open_channel', { kind, channelId, config }),
  closeChannel: (channelId: string) =>
    invoke<boolean>('omni_close_channel', { channelId }),
  listOpenChannels: () => invoke<string[]>('omni_list_open_channels'),
  getSafetyState: () => invoke<SafetyStateSummary>('omni_get_safety_state'),
  commitL0Proposal: (approval: HumanApproval) =>
    invoke<number>('omni_commit_l0_proposal', { approval }),
  humanPreemptChannel: (channelId: string) =>
    invoke<number>('omni_human_preempt_channel', { channelId }),
  freezeBlackboxSnapshot: (reason: string) =>
    invoke<BlackboxSnapshot>('omni_freeze_blackbox_snapshot', { reason }),
};
