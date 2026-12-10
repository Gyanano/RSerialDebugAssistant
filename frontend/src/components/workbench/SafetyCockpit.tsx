import React, { useState } from 'react';
import { ShieldAlert, ShieldCheck, AlertOctagon, RefreshCw } from 'lucide-react';
import { useTheme } from '../../contexts/ThemeContext';
import { L0ChangeProposal, omniApi, SafetyStateSummary } from '../../utils/omniApi';
import { toast } from 'sonner';
import { Button } from '../ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '../ui/card';
import { Input } from '../ui/input';

interface SafetyCockpitProps {
  safety: SafetyStateSummary | null;
  openChannels: string[];
  onRefresh: () => void;
}

export const SafetyCockpit: React.FC<SafetyCockpitProps> = ({
  safety,
  openChannels,
  onRefresh,
}) => {
  const { colors } = useTheme();
  const [preemptChannel, setPreemptChannel] = useState<string>('');

  const handleApproveL0 = async (p: L0ChangeProposal) => {
    const isHighRisk =
      p.semantic_direction === 'relax' || p.semantic_direction === 'remove';
    if (
      isHighRisk &&
      !window.confirm(
        `High-risk L0 ${p.semantic_direction.toUpperCase()} on "${p.target_rule_id}". Confirm signing and committing?`
      )
    ) {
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
      toast.success(`Committed L0 proposal ${p.proposal_id} → Policy v${newVer}`);
      onRefresh();
    } catch (err) {
      toast.error(`L0 commit rejected: ${err}`);
    }
  };

  const handlePreempt = async (target: string) => {
    const ch = target.trim();
    if (!ch) return;
    try {
      const epoch = await omniApi.humanPreemptChannel(ch);
      toast.warning(`Human preempted ${ch} (State Epoch ${epoch})`);
      setPreemptChannel('');
      onRefresh();
    } catch (err) {
      toast.error(`Preemption failed: ${err}`);
    }
  };

  return (
    <div className="flex-1 overflow-y-auto p-6 space-y-5">
      <div className="flex items-center justify-between gap-4">
        <div>
          <h2 className="text-lg font-semibold flex items-center gap-2" style={{ color: colors.textPrimary }}>
            <ShieldCheck size={18} style={{ color: colors.accent }} />
            Safety Governance Cockpit (L0 ∧ L1 ∧ L2)
          </h2>
          <p className="text-xs mt-0.5" style={{ color: colors.textSecondary }}>
            Strict AND execution kernel: L0 Propose-then-Sign policy, L1 Monotonic Ratchet, and L2 Agent Sandbox.
          </p>
        </div>
        <Button
          variant="outline"
          size="sm"
          onClick={onRefresh}
          style={{
            backgroundColor: colors.buttonSecondaryBg,
            color: colors.textPrimary,
            borderColor: colors.border,
          }}
        >
          <RefreshCw size={13} className="mr-1.5" />
          Refresh State
        </Button>
      </div>

      {/* KPI Strip */}
      <div className="grid grid-cols-1 md:grid-cols-3 gap-4">
        <Card className="shadow-none" style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}>
          <CardContent className="p-4">
            <div className="text-xs uppercase tracking-wider" style={{ color: colors.textTertiary }}>
              L0 Policy Version
            </div>
            <div className="text-2xl font-bold font-mono mt-1" style={{ color: colors.textPrimary }}>
              v{safety?.policy_version ?? 1}
            </div>
            <div className="text-[11px] mt-1" style={{ color: colors.textSecondary }}>
              CAS-protected rule manifest
            </div>
          </CardContent>
        </Card>

        <Card className="shadow-none" style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}>
          <CardContent className="p-4">
            <div className="text-xs uppercase tracking-wider" style={{ color: colors.textTertiary }}>
              State Epoch (Preemption)
            </div>
            <div className="text-2xl font-bold font-mono mt-1" style={{ color: colors.accent }}>
              {safety?.state_epoch ?? 0}
            </div>
            <div className="text-[11px] mt-1" style={{ color: colors.textSecondary }}>
              Invalidates stale AI agent writes
            </div>
          </CardContent>
        </Card>

        <Card className="shadow-none" style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}>
          <CardContent className="p-4">
            <div className="text-xs uppercase tracking-wider" style={{ color: colors.textTertiary }}>
              Pending L0 Proposals
            </div>
            <div
              className="text-2xl font-bold font-mono mt-1"
              style={{
                color:
                  (safety?.pending_l0_proposals.length ?? 0) > 0
                    ? colors.warning
                    : colors.success,
              }}
            >
              {safety?.pending_l0_proposals.length ?? 0}
            </div>
            <div className="text-[11px] mt-1" style={{ color: colors.textSecondary }}>
              Awaiting operator signature
            </div>
          </CardContent>
        </Card>
      </div>

      {/* Human Priority Preemption Bar */}
      <Card
        className="shadow-none"
        style={{ backgroundColor: colors.bgSurface, borderColor: colors.danger }}
      >
        <CardHeader className="p-4 pb-3">
          <CardTitle className="text-sm flex items-center gap-2" style={{ color: colors.danger }}>
            <AlertOctagon size={15} />
            Human Priority Preemption
          </CardTitle>
          <CardDescription className="text-xs" style={{ color: colors.textSecondary }}>
            Immediately bumps State Epoch and revokes AI Agent write authority on a channel.
          </CardDescription>
        </CardHeader>
        <CardContent className="p-4 pt-0 space-y-3">
          <div className="flex gap-2">
            <Input
              value={preemptChannel}
              onChange={(e) => setPreemptChannel(e.target.value)}
              placeholder="Channel ID (e.g. can:vcan0)"
              className="font-mono text-xs h-8 flex-1"
              style={{
                backgroundColor: colors.bgInput,
                borderColor: colors.border,
                color: colors.textPrimary,
              }}
            />
            <Button
              size="sm"
              onClick={() => handlePreempt(preemptChannel)}
              disabled={!preemptChannel.trim()}
              style={{ backgroundColor: colors.danger, color: '#ffffff' }}
            >
              Preempt Now
            </Button>
          </div>

          {openChannels.length > 0 && (
            <div className="flex flex-wrap gap-2">
              {openChannels.map((ch) => (
                <Button
                  key={ch}
                  variant="outline"
                  size="sm"
                  onClick={() => handlePreempt(ch)}
                  className="h-7 text-xs font-mono"
                  style={{
                    backgroundColor: colors.bgInput,
                    borderColor: colors.danger,
                    color: colors.danger,
                  }}
                >
                  Preempt {ch}
                </Button>
              ))}
            </div>
          )}
        </CardContent>
      </Card>

      {/* Pending L0 Proposals Queue */}
      <Card
        className="shadow-none"
        style={{ backgroundColor: colors.bgSurface, borderColor: colors.border }}
      >
        <CardHeader className="p-4 pb-3">
          <CardTitle className="text-sm flex items-center gap-2" style={{ color: colors.textPrimary }}>
            <ShieldAlert size={15} style={{ color: colors.warning }} />
            L0 Propose-then-Sign Approval Queue
          </CardTitle>
        </CardHeader>
        <CardContent className="p-4 pt-0 space-y-3">
          {!safety || safety.pending_l0_proposals.length === 0 ? (
            <div className="text-xs py-4 text-center" style={{ color: colors.textTertiary }}>
              No pending L0 proposals. All safety rules are sealed.
            </div>
          ) : (
            safety.pending_l0_proposals.map((p) => {
              const isHighRisk =
                p.semantic_direction === 'relax' || p.semantic_direction === 'remove';
              return (
                <div
                  key={p.proposal_id}
                  className="p-3.5 rounded-lg border flex flex-col md:flex-row md:items-center justify-between gap-3"
                  style={{
                    backgroundColor: colors.bgInput,
                    borderColor: isHighRisk ? colors.danger : colors.border,
                  }}
                >
                  <div className="space-y-1 min-w-0">
                    <div className="flex items-center gap-2 flex-wrap">
                      <span
                        className="px-2 py-0.5 rounded text-[10px] font-bold uppercase"
                        style={{
                          backgroundColor: isHighRisk ? colors.danger : colors.accent,
                          color: '#ffffff',
                        }}
                      >
                        {p.semantic_direction}
                      </span>
                      <span className="text-xs font-mono font-semibold" style={{ color: colors.textPrimary }}>
                        {p.target_rule_id}
                      </span>
                      <span className="text-[11px] font-mono" style={{ color: colors.textTertiary }}>
                        base v{p.base_policy_version}
                      </span>
                    </div>
                    <p className="text-xs" style={{ color: colors.textSecondary }}>
                      {p.rationale}
                    </p>
                    <div className="text-[10px] font-mono truncate" style={{ color: colors.textTertiary }}>
                      digest: {p.content_digest}
                    </div>
                  </div>

                  <Button
                    size="sm"
                    onClick={() => handleApproveL0(p)}
                    style={{
                      backgroundColor: isHighRisk ? colors.danger : colors.success,
                      color: '#ffffff',
                    }}
                  >
                    {isHighRisk ? 'Confirm & Sign High-Risk' : 'Sign & Commit'}
                  </Button>
                </div>
              );
            })
          )}
        </CardContent>
      </Card>
    </div>
  );
};
