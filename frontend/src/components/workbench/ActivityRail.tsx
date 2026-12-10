import React from 'react';
import {
  Terminal,
  FileCode2,
  Activity,
  BellRing,
  Network,
  ShieldCheck,
  HardDriveDownload,
  Settings,
  PanelLeftClose,
  PanelLeft,
} from 'lucide-react';
import { useTheme } from '../../contexts/ThemeContext';
import { Button } from '../ui/button';
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from '../ui/tooltip';
import { WORKBENCH_VIEWS, WorkbenchViewId } from './registry';

interface ActivityRailProps {
  activeView: WorkbenchViewId;
  onSelectView: (view: WorkbenchViewId) => void;
  sidebarCollapsed: boolean;
  onToggleSidebar: () => void;
  onOpenSettings: () => void;
  pendingL0Count: number;
  openChannelCount: number;
  alertCount?: number;
}

const VIEW_ICONS: Record<WorkbenchViewId, React.ReactNode> = {
  console: <Terminal size={19} />,
  protocol: <FileCode2 size={19} />,
  plotter: <Activity size={19} />,
  triggers: <BellRing size={19} />,
  transports: <Network size={19} />,
  safety: <ShieldCheck size={19} />,
  blackbox: <HardDriveDownload size={19} />,
};

export const ActivityRail: React.FC<ActivityRailProps> = ({
  activeView,
  onSelectView,
  sidebarCollapsed,
  onToggleSidebar,
  onOpenSettings,
  pendingL0Count,
  openChannelCount,
  alertCount = 0,
}) => {
  const { colors } = useTheme();
  const activeMeta = WORKBENCH_VIEWS.find((v) => v.id === activeView);

  return (
    <aside
      className="w-[52px] min-w-[52px] flex flex-col items-center justify-between py-3 select-none z-30"
      style={{
        backgroundColor: colors.bgHeader,
        borderRight: `1px solid ${colors.borderDark}`,
      }}
    >
      {/* Top primary workbench views */}
      <div className="flex flex-col items-center gap-2 w-full">
        {WORKBENCH_VIEWS.map((view) => {
          const isActive = view.id === activeView;
          const badge =
            view.id === 'safety' && pendingL0Count > 0
              ? pendingL0Count
              : view.id === 'triggers' && alertCount > 0
              ? alertCount
              : view.id === 'transports' && openChannelCount > 0
              ? openChannelCount
              : null;

          return (
            <TooltipProvider key={view.id}>
              <Tooltip>
                <TooltipTrigger asChild>
                  <div className="relative w-full flex justify-center">
                    {isActive && (
                      <span
                        className="absolute left-0 top-1.5 bottom-1.5 w-[3px] rounded-r"
                        style={{ backgroundColor: colors.accent }}
                      />
                    )}
                    <Button
                      variant="ghost"
                      size="icon"
                      onClick={() => onSelectView(view.id)}
                      className="h-10 w-10 rounded-lg relative"
                      style={{
                        color: isActive ? colors.accent : colors.textSecondary,
                        backgroundColor: isActive ? colors.bgHover : 'transparent',
                      }}
                    >
                      {VIEW_ICONS[view.id]}
                      {badge !== null && (
                        <span
                          className="absolute -top-0.5 -right-0.5 min-w-[16px] h-4 px-1 rounded-full text-[10px] font-bold flex items-center justify-center text-white"
                          style={{
                            backgroundColor:
                              view.id === 'safety' ? colors.danger : colors.accent,
                          }}
                        >
                          {badge}
                        </span>
                      )}
                    </Button>
                  </div>
                </TooltipTrigger>
                <TooltipContent side="right">
                  <p className="font-medium">{view.label}</p>
                  <p className="text-xs opacity-80">{view.description}</p>
                </TooltipContent>
              </Tooltip>
            </TooltipProvider>
          );
        })}
      </div>

      {/* Bottom utility actions */}
      <div className="flex flex-col items-center gap-2">
        {activeMeta?.hasSidebar && (
          <TooltipProvider>
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant="ghost"
                  size="icon"
                  onClick={onToggleSidebar}
                  className="h-9 w-9 rounded-lg"
                  style={{ color: colors.textSecondary }}
                >
                  {sidebarCollapsed ? <PanelLeft size={18} /> : <PanelLeftClose size={18} />}
                </Button>
              </TooltipTrigger>
              <TooltipContent side="right">
                <p>{sidebarCollapsed ? 'Expand Sidebar' : 'Collapse Sidebar'}</p>
              </TooltipContent>
            </Tooltip>
          </TooltipProvider>
        )}

        <TooltipProvider>
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                variant="ghost"
                size="icon"
                onClick={onOpenSettings}
                className="h-9 w-9 rounded-lg"
                style={{ color: colors.textSecondary }}
              >
                <Settings size={18} />
              </Button>
            </TooltipTrigger>
            <TooltipContent side="right">
              <p>Settings</p>
            </TooltipContent>
          </Tooltip>
        </TooltipProvider>
      </div>
    </aside>
  );
};
