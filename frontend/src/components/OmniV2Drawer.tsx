import React, { useEffect, useState } from 'react';
import {
  BlackboxSnapshot,
  L0ChangeProposal,
  omniApi,
  SafetyStateSummary,
  TransportKindInfo,
} from '../utils/omniApi';

export const OmniV2Drawer: React.FC = () => {
  const [transports, setTransports] = useState<TransportKindInfo[]>([]);
  const [safety, setSafety] = useState<SafetyStateSummary | null>(null);
  const [snapshot, setSnapshot] = useState<BlackboxSnapshot | null>(null);
  const [statusMsg, setStatusMsg] = useState<string>('');

  const refresh = async () => {
    try {
      const [t, s] = await Promise.all([
        omniApi.listTransports(),
        omniApi.getSafetyState(),
      ]);
      setTransports(t);
      setSafety(s);
    } catch (err) {
      setStatusMsg(String(err));
    }
  };

  useEffect(() => {
    void refresh();
  }, []);

  const handleApproveL0 = async (p: L0ChangeProposal) => {
    const isHighRisk =
      p.semantic_direction === 'relax' || p.semantic_direction === 'remove';
    if (
      isHighRisk &&
      !window.confirm(
        `High-risk L0 ${p.semantic_direction.toUpperCase()} on "${p.target_rule_id}". Confirm signing and committing?`
      )
    ) {
      setStatusMsg(`Cancelled high-risk L0 commit for ${p.proposal_id}`);
      return;
    }
    try {
      const newVer = await omniApi.commitL0Proposal({
        proposal_id: p.proposal_id,
        expected_policy_version: p.base_policy_version,
        expected_content_digest: p.content_digest,
        approver: 'local-operator',
        confirmed_high_risk: isHighRisk,
        signature: `ui-sign-${Date.now()}`,
      });
      setStatusMsg(`Committed L0 proposal ${p.proposal_id} -> policy v${newVer}`);
      await refresh();
    } catch (err) {
      setStatusMsg(`Commit rejected: ${String(err)}`);
    }
  };

  const handleFreezeBlackbox = async () => {
    try {
      const snap = await omniApi.freezeBlackboxSnapshot('manual-operator-freeze');
      setSnapshot(snap);
      setStatusMsg(`Blackbox frozen (${snap.frames.length} frames)`);
    } catch (err) {
      setStatusMsg(String(err));
    }
  };

  return (
    <div className="p-4 space-y-4 text-sm">
      <div className="flex items-center justify-between">
        <h3 className="font-semibold">OmniDebug v2 Kernel</h3>
        <button
          type="button"
          onClick={() => void refresh()}
          className="px-2 py-1 rounded border text-xs"
        >
          Refresh
        </button>
      </div>

      {statusMsg && (
        <div className="p-2 rounded bg-muted text-xs break-all">{statusMsg}</div>
      )}

      <div>
        <div className="font-medium mb-1">Registered Transports</div>
        <div className="flex flex-wrap gap-1.5">
          {transports.map((t) => (
            <span
              key={t.kind}
              className="px-2 py-0.5 rounded bg-secondary text-xs font-mono"
            >
              {t.kind} ({t.is_message_oriented ? 'msg' : 'stream'})
            </span>
          ))}
        </div>
      </div>

      {safety && (
        <div className="space-y-2">
          <div className="font-medium">
            Safety Kernel · Policy v{safety.policy_version} · Epoch {safety.state_epoch}
          </div>
          <div className="text-xs text-muted-foreground">
            L0: {safety.l0_rules.length} · L1: {safety.l1_rules.length} · L2:{' '}
            {safety.l2_rules.length}
          </div>

          {safety.pending_l0_proposals.length > 0 && (
            <div className="space-y-2">
              <div className="font-medium text-xs">Pending L0 Proposals</div>
              {safety.pending_l0_proposals.map((p) => (
                <div
                  key={p.proposal_id}
                  className="p-2 border rounded space-y-1 text-xs"
                >
                  <div className="flex justify-between">
                    <span className="font-mono">{p.target_rule_id}</span>
                    <span className="uppercase font-semibold">
                      {p.semantic_direction}
                    </span>
                  </div>
                  <p className="text-muted-foreground">{p.rationale}</p>
                  <button
                    type="button"
                    onClick={() => void handleApproveL0(p)}
                    className="px-2 py-1 rounded bg-primary text-primary-foreground text-xs"
                  >
                    Sign &amp; Commit L0
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      <div className="space-y-2">
        <button
          type="button"
          onClick={() => void handleFreezeBlackbox()}
          className="px-3 py-1.5 rounded border text-xs font-medium"
        >
          Freeze Blackbox Snapshot
        </button>
        {snapshot && (
          <div className="text-xs text-muted-foreground">
            Frozen at {snapshot.frozen_at_wall} · {snapshot.frames.length} frames
            (dropped {snapshot.dropped_frames})
          </div>
        )}
      </div>
    </div>
  );
};
