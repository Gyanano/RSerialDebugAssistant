import React from 'react';
import { Radio, Plus, X, Shield } from 'lucide-react';
import { useTheme } from '../../contexts/ThemeContext';
import { WorkbenchViewId } from './registry';

interface ChannelTabBarProps {
  activeView: WorkbenchViewId;
  onSelectView: (view: WorkbenchViewId) => void;
  legacyPortName: string | null;
  legacyConnected: boolean;
  openOmniChannels: string[];
  onCloseOmniChannel: (channelId: string) => void;
  policyVersion: number;
  stateEpoch: number;
}

export const ChannelTabBar: React.FC<ChannelTabBarProps> = ({
  activeView,
  onSelectView,
  legacyPortName,
  legacyConnected,
  openOmniChannels,
  onCloseOmniChannel,
  policyVersion,
  stateEpoch,
}) => {
  const { colors } = useTheme();

  return (
    <div
      className="h-9 px-3 flex items-center justify-between gap-2 text-xs select-none overflow-x-auto"
      style={{
        backgroundColor: colors.bgHeader,
        borderBottom: `1px solid ${colors.borderDark}`,
      }}
    >
      <div className="flex items-center gap-1.5 min-w-0">
        {/* Primary Serial Console Tab */}
        <button
          type="button"
          onClick={() => onSelectView('console')}
          className="flex items-center gap-1.5 px-2.5 py-1 rounded-md transition-colors whitespace-nowrap"
          style={{
            backgroundColor: activeView === 'console' ? colors.bgSurface : 'transparent',
            color: activeView === 'console' ? colors.textPrimary : colors.textSecondary,
            border: `1px solid ${activeView === 'console' ? colors.border : 'transparent'}`,
          }}
        >
          <span
            className="w-2 h-2 rounded-full"
            style={{
              backgroundColor: legacyConnected ? colors.success : colors.textTertiary,
            }}
          />
          <Radio size={12} />
          <span className="font-medium">
            {legacyPortName ? `UART · ${legacyPortName}` : 'Serial Console'}
          </span>
        </button>

        {/* Active v2 Multi-Transport Channel Pills */}
        {openOmniChannels.map((ch) => (
          <div
            key={ch}
            className="flex items-center gap-1.5 px-2.5 py-1 rounded-md whitespace-nowrap"
            style={{
              backgroundColor:
                activeView === 'transports' ? colors.bgSurface : colors.bgHover,
              color: colors.textPrimary,
              border: `1px solid ${colors.border}`,
            }}
          >
            <span
              className="w-2 h-2 rounded-full"
              style={{ backgroundColor: colors.accent }}
            />
            <button
              type="button"
              onClick={() => onSelectView('transports')}
              className="font-mono text-[11px]"
            >
              {ch}
            </button>
            <button
              type="button"
              onClick={() => onCloseOmniChannel(ch)}
              className="opacity-60 hover:opacity-100"
              title={`Close ${ch}`}
            >
              <X size={11} />
            </button>
          </div>
        ))}

        {/* Quick Add Transport Button */}
        <button
          type="button"
          onClick={() => onSelectView('transports')}
          className="flex items-center gap-1 px-2 py-1 rounded-md transition-colors whitespace-nowrap"
          style={{ color: colors.textSecondary }}
          title="Open a new UART / TCP / UDP / CAN / BLE channel"
        >
          <Plus size={12} />
          <span>Channel</span>
        </button>
      </div>

      {/* Live Kernel Safety Badge */}
      <button
        type="button"
        onClick={() => onSelectView('safety')}
        className="flex items-center gap-1.5 px-2.5 py-1 rounded-md font-mono text-[11px] whitespace-nowrap"
        style={{
          backgroundColor: colors.bgHover,
          color: colors.textSecondary,
          border: `1px solid ${colors.borderLight}`,
        }}
        title="Open L0/L1/L2 Safety Governance Cockpit"
      >
        <Shield size={12} style={{ color: colors.success }} />
        <span>Policy v{policyVersion}</span>
        <span>·</span>
        <span>Epoch {stateEpoch}</span>
      </button>
    </div>
  );
};
