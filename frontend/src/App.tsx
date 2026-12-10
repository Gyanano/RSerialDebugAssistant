import React, { useState, useEffect, useCallback, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Settings, PanelLeftClose } from 'lucide-react';
import PortSelector from './components/PortSelector';
import ConfigPanel from './components/ConfigPanel';
import LogViewer from './components/LogViewer';
import SendPanel, { SEND_PANEL_MIN_HEIGHTS } from './components/SendPanel';
import StatusBar from './components/StatusBar';
import SettingsModal from './components/SettingsModal';
import { ActivityRail } from './components/workbench/ActivityRail';
import { ChannelTabBar } from './components/workbench/ChannelTabBar';
import { ProtocolWorkspace } from './components/workbench/ProtocolWorkspace';
import { PlotterWorkspace } from './components/workbench/PlotterWorkspace';
import { TriggersWorkspace } from './components/workbench/TriggersWorkspace';
import { TransportsWorkspace } from './components/workbench/TransportsWorkspace';
import { SafetyCockpit } from './components/workbench/SafetyCockpit';
import { BlackboxWorkspace } from './components/workbench/BlackboxWorkspace';
import { WorkbenchViewId } from './components/workbench/registry';
import { omniApi, SafetyStateSummary } from './utils/omniApi';
import {
  CustomBinarySchema,
  DEFAULT_CUSTOM_SCHEMA,
  parseFrame,
  ProtocolTemplateId,
} from './utils/protocolParser';
import {
  applyLineEnding,
  AutoResponseRule,
  loadAutoResponseRules,
  matchesAutoResponseRule,
  saveAutoResponseRules,
} from './utils/autoResponse';
import {
  DataTriggerRule,
  evaluateTriggerRule,
  loadTriggerRules,
  saveTriggerRules,
  TriggerEvent,
} from './utils/dataTriggers';
import { SerialPortInfo, SerialConfig, LogEntry, ConnectionStatus, DataFormat, ChecksumConfig, QuickCommandList, QuickCommand, LineEnding, TextEncoding, FrameSegmentationConfig } from './types';
import { useTheme } from './contexts/ThemeContext';
import { useTranslation } from './i18n';
import { useSerialLogs } from './hooks/useSerialLogs';
import { appendChecksum } from './utils/checksum';
import { loadTimezone, formatDateForFilename, getSystemTimezoneOffset, parseUtcOffset } from './utils/timezone';
import { Toaster } from './components/ui/sonner';
import { toast } from 'sonner';
import { Button } from './components/ui/button';
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from './components/ui/tooltip';

const QUICK_COMMANDS_STORAGE_KEY = 'serial-debug-quick-commands';
const STORAGE_KEY_TEXT_ENCODING = 'serialDebug_textEncoding';
const STORAGE_KEY_SIDEBAR_WIDTH = 'serialDebug_sidebarWidth';
const STORAGE_KEY_SIDEBAR_COLLAPSED = 'serialDebug_sidebarCollapsed';
const STORAGE_KEY_LOG_VIEWER_HEIGHT = 'serialDebug_logViewerHeight';
const STORAGE_KEY_FRAME_SEGMENTATION = 'serialDebug_frameSegmentation';
const INITIAL_COMMANDS = 20;

// Layout constants
const DEFAULT_SIDEBAR_WIDTH = 320;
const MIN_SIDEBAR_WIDTH = 200;
const AUTO_COLLAPSE_THRESHOLD = 640;
const MIN_LOG_VIEWER_HEIGHT = 150;
const DEFAULT_SEND_PANEL_MIN_HEIGHT = SEND_PANEL_MIN_HEIGHTS.normalText;
const DEFAULT_LOG_VIEWER_RATIO = 0.65;

const createEmptyCommand = (): QuickCommand => ({
  id: crypto.randomUUID(),
  name: '',
  selected: false,
  isHex: false,
  content: '',
  lineEnding: 'None',
});

const createDefaultList = (): QuickCommandList => ({
  id: crypto.randomUUID(),
  name: 'Default',
  commands: Array.from({ length: INITIAL_COMMANDS }, createEmptyCommand),
});

const loadQuickCommandsFromStorage = (): { lists: QuickCommandList[]; currentListId: string } => {
  try {
    const stored = localStorage.getItem(QUICK_COMMANDS_STORAGE_KEY);
    if (stored) {
      const parsed = JSON.parse(stored);
      if (parsed.lists && parsed.lists.length > 0) {
        // Ensure backward compatibility: add missing 'name' field to commands
        const migratedLists = parsed.lists.map((list: QuickCommandList) => ({
          ...list,
          commands: list.commands.map((cmd: QuickCommand) => ({
            ...cmd,
            name: cmd.name ?? '',  // Default to empty string if name doesn't exist
          })),
        }));
        return { lists: migratedLists, currentListId: parsed.currentListId };
      }
    }
  } catch (e) {
    console.error('Failed to load quick commands from storage:', e);
  }
  const defaultList = createDefaultList();
  return { lists: [defaultList], currentListId: defaultList.id };
};

const saveQuickCommandsToStorage = (lists: QuickCommandList[], currentListId: string) => {
  try {
    localStorage.setItem(QUICK_COMMANDS_STORAGE_KEY, JSON.stringify({ lists, currentListId }));
  } catch (e) {
    console.error('Failed to save quick commands to storage:', e);
  }
};

const getTextEncoding = (): TextEncoding => {
  const saved = localStorage.getItem(STORAGE_KEY_TEXT_ENCODING);
  return (saved === 'utf-8' || saved === 'gbk') ? saved : 'utf-8';
};

// Layout persistence helpers
const getSavedSidebarWidth = (): number => {
  const saved = localStorage.getItem(STORAGE_KEY_SIDEBAR_WIDTH);
  if (saved) {
    const width = parseInt(saved, 10);
    if (!isNaN(width) && width >= MIN_SIDEBAR_WIDTH) {
      return width;
    }
  }
  return DEFAULT_SIDEBAR_WIDTH;
};

const getSavedSidebarCollapsed = (): boolean => {
  return localStorage.getItem(STORAGE_KEY_SIDEBAR_COLLAPSED) === 'true';
};

const getSavedLogViewerHeight = (): number | null => {
  const saved = localStorage.getItem(STORAGE_KEY_LOG_VIEWER_HEIGHT);
  if (saved) {
    const height = parseInt(saved, 10);
    if (!isNaN(height) && height >= MIN_LOG_VIEWER_HEIGHT) {
      return height;
    }
  }
  return null;
};

function App() {
  const { colors } = useTheme();
  const { t } = useTranslation();
  const [ports, setPorts] = useState<SerialPortInfo[]>([]);
  const [selectedPort, setSelectedPort] = useState<string>('');
  const [showSettings, setShowSettings] = useState(false);
  const [activeView, setActiveView] = useState<WorkbenchViewId>('console');
  const [openOmniChannels, setOpenOmniChannels] = useState<string[]>([]);
  const [omniSafety, setOmniSafety] = useState<SafetyStateSummary | null>(null);
  const [protocolTemplate, setProtocolTemplate] = useState<ProtocolTemplateId>('key-value');
  const [customBinarySchema, setCustomBinarySchema] =
    useState<CustomBinarySchema>(DEFAULT_CUSTOM_SCHEMA);
  const [autoResponseEnabled, setAutoResponseEnabled] = useState<boolean>(false);
  const [autoResponseRules, setAutoResponseRules] = useState<AutoResponseRule[]>(
    loadAutoResponseRules
  );
  const lastAutoRespLogIdRef = useRef<string | null>(null);
  const [triggerRules, setTriggerRules] = useState<DataTriggerRule[]>(loadTriggerRules);
  const [triggerEvents, setTriggerEvents] = useState<TriggerEvent[]>([]);
  const lastTriggerLogIdRef = useRef<string | null>(null);
  const [config, setConfig] = useState<SerialConfig>({
    baud_rate: 115200,
    data_bits: 'Eight',
    parity: 'None',
    stop_bits: 'One',
    flow_control: 'None',
    timeout: 1000,
  });
  const [connectionStatus, setConnectionStatus] = useState<ConnectionStatus>({
    is_connected: false,
    port_name: null,
    config: null,
    bytes_sent: 0,
    bytes_received: 0,
    connection_time: null,
  });
  const [polledLogs, setPolledLogs] = useState<LogEntry[]>([]);
  // RFC #3 Step 4: event push is the default log path; set
  // localStorage 'serialEventPush' = '0' to roll back to 100ms polling.
  const [eventPush] = useState(() => localStorage.getItem('serialEventPush') !== '0');
  const { logs: pushedLogs, clearLogs: clearPushedLogs } = useSerialLogs(eventPush);
  const logs = eventPush ? pushedLogs : polledLogs;
  const [sendText, setSendText] = useState('');
  const [sendFormat, setSendFormat] = useState<DataFormat>('Text');
  const [checksumConfig, setChecksumConfig] = useState<ChecksumConfig>({
    type: 'None',
    startIndex: 0,   // 0 = first byte
    endIndex: -1,    // -1 = last byte (include all)
  });
  const [isLoading, setIsLoading] = useState(false);
  const [userHasSelectedPort, setUserHasSelectedPort] = useState(false);

  // Layout state
  const [sidebarWidth, setSidebarWidth] = useState<number>(getSavedSidebarWidth);
  const [sidebarCollapsed, setSidebarCollapsed] = useState<boolean>(getSavedSidebarCollapsed);
  const [logViewerHeight, setLogViewerHeight] = useState<number | null>(getSavedLogViewerHeight);
  const [isResizingSidebar, setIsResizingSidebar] = useState(false);
  const [isResizingVertical, setIsResizingVertical] = useState(false);
  const [wasAutoCollapsed, setWasAutoCollapsed] = useState(false);
  const [sendPanelMinHeight, setSendPanelMinHeight] = useState<number>(DEFAULT_SEND_PANEL_MIN_HEIGHT);

  // Refs for resize handling
  const mainContentRef = useRef<HTMLDivElement>(null);
  const sidebarResizeRef = useRef<{ startX: number; startWidth: number } | null>(null);
  const verticalResizeRef = useRef<{ startY: number; startHeight: number } | null>(null);

  // Quick Command Lists state
  const [quickCommandLists, setQuickCommandLists] = useState<QuickCommandList[]>(() => {
    const { lists } = loadQuickCommandsFromStorage();
    return lists;
  });
  const [currentQuickCommandListId, setCurrentQuickCommandListId] = useState<string>(() => {
    const { currentListId } = loadQuickCommandsFromStorage();
    return currentListId;
  });

  // 使用useRef来保存最新的状态值，避免闭包陷阱
  const selectedPortRef = useRef(selectedPort);
  const userHasSelectedPortRef = useRef(userHasSelectedPort);

  // 更新ref值
  useEffect(() => {
    selectedPortRef.current = selectedPort;
  }, [selectedPort]);

  useEffect(() => {
    userHasSelectedPortRef.current = userHasSelectedPort;
  }, [userHasSelectedPort]);

  // Persist quick commands to localStorage
  useEffect(() => {
    saveQuickCommandsToStorage(quickCommandLists, currentQuickCommandListId);
  }, [quickCommandLists, currentQuickCommandListId]);

  // Persist layout settings to localStorage
  useEffect(() => {
    localStorage.setItem(STORAGE_KEY_SIDEBAR_WIDTH, sidebarWidth.toString());
  }, [sidebarWidth]);

  useEffect(() => {
    localStorage.setItem(STORAGE_KEY_SIDEBAR_COLLAPSED, sidebarCollapsed.toString());
  }, [sidebarCollapsed]);

  useEffect(() => {
    if (logViewerHeight !== null) {
      localStorage.setItem(STORAGE_KEY_LOG_VIEWER_HEIGHT, logViewerHeight.toString());
    }
  }, [logViewerHeight]);

  // Adjust log viewer height when send panel min height changes
  useEffect(() => {
    if (!mainContentRef.current || logViewerHeight === null) return;

    const mainContentRect = mainContentRef.current.getBoundingClientRect();
    const maxLogViewerHeight = mainContentRect.height - sendPanelMinHeight;

    if (logViewerHeight > maxLogViewerHeight) {
      setLogViewerHeight(Math.max(MIN_LOG_VIEWER_HEIGHT, maxLogViewerHeight));
    }
  }, [sendPanelMinHeight, logViewerHeight]);

  // Window resize handler for auto-collapse
  useEffect(() => {
    const handleWindowResize = () => {
      const windowWidth = window.innerWidth;
      if (windowWidth < AUTO_COLLAPSE_THRESHOLD && !sidebarCollapsed) {
        setSidebarCollapsed(true);
        setWasAutoCollapsed(true);
      } else if (windowWidth >= AUTO_COLLAPSE_THRESHOLD && wasAutoCollapsed && sidebarCollapsed) {
        setSidebarCollapsed(false);
        setWasAutoCollapsed(false);
      }
    };

    window.addEventListener('resize', handleWindowResize);
    // Check on mount
    handleWindowResize();

    return () => window.removeEventListener('resize', handleWindowResize);
  }, [sidebarCollapsed, wasAutoCollapsed]);

  // Sidebar resize handlers
  const handleSidebarResizeStart = useCallback((e: React.MouseEvent) => {
    e.preventDefault();
    setIsResizingSidebar(true);
    sidebarResizeRef.current = {
      startX: e.clientX,
      startWidth: sidebarWidth,
    };
  }, [sidebarWidth]);

  const handleSidebarResizeMove = useCallback((e: MouseEvent) => {
    if (!isResizingSidebar || !sidebarResizeRef.current) return;

    const deltaX = e.clientX - sidebarResizeRef.current.startX;
    const newWidth = sidebarResizeRef.current.startWidth + deltaX;
    const maxWidth = window.innerWidth * 0.5;
    const clampedWidth = Math.max(MIN_SIDEBAR_WIDTH, Math.min(maxWidth, newWidth));
    setSidebarWidth(clampedWidth);
  }, [isResizingSidebar]);

  const handleSidebarResizeEnd = useCallback(() => {
    setIsResizingSidebar(false);
    sidebarResizeRef.current = null;
  }, []);

  // Vertical resize handlers (between log viewer and send panel)
  const handleVerticalResizeStart = useCallback((e: React.MouseEvent) => {
    e.preventDefault();
    if (!mainContentRef.current) return;

    setIsResizingVertical(true);
    const mainContentRect = mainContentRef.current.getBoundingClientRect();
    const currentLogHeight = logViewerHeight ?? mainContentRect.height * DEFAULT_LOG_VIEWER_RATIO;

    verticalResizeRef.current = {
      startY: e.clientY,
      startHeight: currentLogHeight,
    };
  }, [logViewerHeight]);

  const handleVerticalResizeMove = useCallback((e: MouseEvent) => {
    if (!isResizingVertical || !verticalResizeRef.current || !mainContentRef.current) return;

    const mainContentRect = mainContentRef.current.getBoundingClientRect();
    const deltaY = e.clientY - verticalResizeRef.current.startY;
    const newHeight = verticalResizeRef.current.startHeight + deltaY;
    const maxHeight = mainContentRect.height - sendPanelMinHeight;
    const clampedHeight = Math.max(MIN_LOG_VIEWER_HEIGHT, Math.min(maxHeight, newHeight));
    setLogViewerHeight(clampedHeight);
  }, [isResizingVertical, sendPanelMinHeight]);

  const handleVerticalResizeEnd = useCallback(() => {
    setIsResizingVertical(false);
    verticalResizeRef.current = null;
  }, []);

  // Global mouse event handlers for resize operations
  useEffect(() => {
    if (isResizingSidebar) {
      document.addEventListener('mousemove', handleSidebarResizeMove);
      document.addEventListener('mouseup', handleSidebarResizeEnd);
      document.body.style.cursor = 'col-resize';
      document.body.style.userSelect = 'none';
    }

    return () => {
      document.removeEventListener('mousemove', handleSidebarResizeMove);
      document.removeEventListener('mouseup', handleSidebarResizeEnd);
      document.body.style.cursor = '';
      document.body.style.userSelect = '';
    };
  }, [isResizingSidebar, handleSidebarResizeMove, handleSidebarResizeEnd]);

  useEffect(() => {
    if (isResizingVertical) {
      document.addEventListener('mousemove', handleVerticalResizeMove);
      document.addEventListener('mouseup', handleVerticalResizeEnd);
      document.body.style.cursor = 'row-resize';
      document.body.style.userSelect = 'none';
    }

    return () => {
      document.removeEventListener('mousemove', handleVerticalResizeMove);
      document.removeEventListener('mouseup', handleVerticalResizeEnd);
      document.body.style.cursor = '';
      document.body.style.userSelect = '';
    };
  }, [isResizingVertical, handleVerticalResizeMove, handleVerticalResizeEnd]);

  // Toggle sidebar collapse
  const toggleSidebarCollapse = useCallback(() => {
    setSidebarCollapsed(prev => !prev);
    setWasAutoCollapsed(false); // User manually toggled, so reset auto-collapse tracking
  }, []);

  // OmniDebug v2 workbench state sync
  const refreshOmniState = useCallback(async () => {
    try {
      const [channels, safety] = await Promise.all([
        omniApi.listOpenChannels(),
        omniApi.getSafetyState(),
      ]);
      setOpenOmniChannels(channels);
      setOmniSafety(safety);
    } catch {
      // Non-Tauri browser preview fallback: keep defaults silently
    }
  }, []);

  useEffect(() => {
    refreshOmniState();
  }, [refreshOmniState, activeView]);

  const handleCloseOmniChannel = useCallback(
    async (channelId: string) => {
      try {
        await omniApi.closeChannel(channelId);
        toast.success(`Closed channel ${channelId}`);
        refreshOmniState();
      } catch (err) {
        toast.error(`Failed to close ${channelId}: ${err}`);
      }
    },
    [refreshOmniState]
  );

  // Persist auto-response rules
  useEffect(() => {
    saveAutoResponseRules(autoResponseRules);
  }, [autoResponseRules]);

  // Persist data trigger rules
  useEffect(() => {
    saveTriggerRules(triggerRules);
  }, [triggerRules]);

  // Evaluate incoming RX logs against enabled Data Triggers & Alerts
  useEffect(() => {
    if (logs.length === 0) return;
    const latest = logs[logs.length - 1];
    const entryKey = `${latest.session ?? 0}:${latest.seq ?? latest.timestamp}:${logs.length}`;
    if (latest.direction !== 'Received' || entryKey === lastTriggerLogIdRef.current) return;
    lastTriggerLogIdRef.current = entryKey;

    const parsed = parseFrame(
      protocolTemplate,
      { text: latest.display_text, rawBytes: latest.data },
      customBinarySchema
    );
    const now = Date.now();
    const fired: TriggerEvent[] = [];
    const firedIds = new Set<string>();

    for (const rule of triggerRules) {
      if (!rule.enabled) continue;
      if (rule.lastTriggeredAt && now - rule.lastTriggeredAt < rule.cooldownMs) continue;
      const msg = evaluateTriggerRule(rule, latest.display_text, parsed.fields);
      if (msg) {
        firedIds.add(rule.id);
        fired.push({
          id: `${now}-${rule.id}`,
          ruleId: rule.id,
          ruleName: rule.name,
          severity: rule.severity,
          message: msg,
          timestamp: new Date().toLocaleTimeString(),
        });
        if (rule.severity === 'critical') {
          toast.error(`${rule.name}: ${msg}`);
        } else if (rule.severity === 'warning') {
          toast.warning(`${rule.name}: ${msg}`);
        } else {
          toast.info(`${rule.name}: ${msg}`);
        }
      }
    }

    if (fired.length > 0) {
      setTriggerRules((prev) =>
        prev.map((r) => (firedIds.has(r.id) ? { ...r, lastTriggeredAt: now } : r))
      );
      setTriggerEvents((prev) => [...fired, ...prev].slice(0, 100));
    }
  }, [logs, triggerRules, protocolTemplate, customBinarySchema]);

  // Evaluate incoming RX logs against enabled Auto-Response rules
  useEffect(() => {
    if (!autoResponseEnabled || !connectionStatus.is_connected || logs.length === 0) return;
    const latest = logs[logs.length - 1];
    const entryKey = `${latest.session ?? 0}:${latest.seq ?? latest.timestamp}:${logs.length}`;
    if (latest.direction !== 'Received' || entryKey === lastAutoRespLogIdRef.current) return;
    lastAutoRespLogIdRef.current = entryKey;

    const now = Date.now();
    const matched = autoResponseRules.filter((rule) => {
      if (!rule.enabled) return false;
      if (rule.lastTriggeredAt && now - rule.lastTriggeredAt < rule.cooldownMs) return false;
      return matchesAutoResponseRule(rule, latest.display_text, latest.data);
    });
    if (matched.length === 0) return;

    const matchedIds = new Set(matched.map((r) => r.id));
    setAutoResponseRules((prev) =>
      prev.map((r) =>
        matchedIds.has(r.id) ? { ...r, hitCount: r.hitCount + 1, lastTriggeredAt: now } : r
      )
    );

    const encoding = getTextEncoding();
    matched.forEach((rule) => {
      const payload =
        rule.replyFormat === 'Text'
          ? applyLineEnding(rule.replyContent, rule.lineEnding)
          : rule.replyContent;
      invoke('send_data', {
        data: payload,
        format: rule.replyFormat,
        encoding,
      }).catch((err) => {
        console.error(`Auto-response "${rule.name}" failed:`, err);
      });
    });
  }, [logs, autoResponseEnabled, autoResponseRules, connectionStatus.is_connected]);

  // 使用useCallback确保函数能访问到最新的状态
  const loadPorts = useCallback(async () => {
    try {
      const availablePorts = await invoke<SerialPortInfo[]>('list_serial_ports');
      setPorts(availablePorts);
      
      // 使用ref获取最新的状态值
      const currentUserHasSelectedPort = userHasSelectedPortRef.current;
      const currentSelectedPort = selectedPortRef.current;
      
      // Case 1: Initial load - auto-select first port if user hasn't made any choice
      if (!currentUserHasSelectedPort && !currentSelectedPort && availablePorts.length > 0) {
        setSelectedPort(availablePorts[0].port_name);
        return;
      }
      
      // Case 2: User has made a selection - preserve it if possible
      if (currentUserHasSelectedPort && currentSelectedPort) {
        const isSelectedPortAvailable = availablePorts.some(p => p.port_name === currentSelectedPort);
        if (!isSelectedPortAvailable) {
          // Only clear if the selected port is no longer available
          setSelectedPort('');
          // Keep userHasSelectedPort as true - respect that they made a choice before
        }
        // If port is still available, do nothing - preserve user's selection
        return;
      }
      
      // Case 3: Fallback - if somehow we have a selected port but no user selection flag
      if (currentSelectedPort && !availablePorts.some(p => p.port_name === currentSelectedPort)) {
        setSelectedPort('');
      }
    } catch (error) {
      console.error('Failed to load ports:', error);
    }
  }, []); // 空依赖数组，因为我们使用ref来访问最新状态

  // Load ports on component mount
  useEffect(() => {
    loadPorts();

    // Initialize log limit from localStorage
    const initLogLimit = async () => {
      const savedMaxLogLines = localStorage.getItem('serialDebug_maxLogLines');
      if (savedMaxLogLines) {
        try {
          await invoke('set_log_limit', { limit: parseInt(savedMaxLogLines, 10) });
        } catch (error) {
          console.error('Failed to initialize log limit:', error);
        }
      }
    };
    initLogLimit();

    // Initialize frame segmentation config from localStorage
    const initFrameSegmentation = async () => {
      const savedConfig = localStorage.getItem(STORAGE_KEY_FRAME_SEGMENTATION);
      if (savedConfig) {
        try {
          const config = JSON.parse(savedConfig) as FrameSegmentationConfig;
          await invoke('set_frame_segmentation', { config });
        } catch (error) {
          console.error('Failed to initialize frame segmentation:', error);
        }
      }
    };
    initFrameSegmentation();

    // Initialize timezone offset for backend recording timestamps
    const initTimezoneOffset = async () => {
      try {
        const tz = loadTimezone();
        const offsetMinutes = tz === 'System'
          ? Math.round(getSystemTimezoneOffset() * 60)  // Convert hours to minutes
          : Math.round(parseUtcOffset(tz) * 60);
        await invoke('set_timezone_offset', { offsetMinutes });
      } catch (error) {
        console.error('Failed to initialize timezone offset:', error);
      }
    };
    initTimezoneOffset();

    // Set up intervals for updating status, logs, and ports
    const statusInterval = setInterval(updateStatus, 1000);
    // Event push (RFC #3 Step 4) replaces the 100ms full-clone log polling;
    // the polling interval only runs in rollback mode.
    const logsInterval = eventPush ? null : setInterval(updateLogs, 100);
    const portsInterval = setInterval(loadPorts, 3000); // Check for new ports every 3 seconds

    return () => {
      clearInterval(statusInterval);
      if (logsInterval !== null) clearInterval(logsInterval);
      clearInterval(portsInterval);
    };
  }, [loadPorts, eventPush]); // 依赖loadPorts函数

  const handlePortSelect = (port: string) => {
    setSelectedPort(port);
    setUserHasSelectedPort(true); // Mark that user has made a manual choice
  };

  const updateStatus = async () => {
    try {
      const status = await invoke<ConnectionStatus>('get_connection_status');
      // Surface an unexpected loss (fatal read error, e.g. cable unplugged)
      // exactly once per transition; manual disconnects carry no error.
      setConnectionStatus((prev) => {
        if (prev.is_connected && !status.is_connected && status.connection_error) {
          toast.error(t('app.connectionLost').replace('{error}', status.connection_error));
        }
        return status;
      });
    } catch (error) {
      console.error('Failed to get status:', error);
    }
  };

  const updateLogs = async () => {
    try {
      const newLogs = await invoke<LogEntry[]>('get_logs');
      setPolledLogs(newLogs);
    } catch (error) {
      console.error('Failed to get logs:', error);
    }
  };

  const handleConnect = async () => {
    if (!selectedPort) return;
    
    setIsLoading(true);
    try {
      await invoke('connect_to_port', {
        portName: selectedPort,
        config: config,
      });
      await updateStatus();
    } catch (error) {
      console.error('Failed to connect:', error);
      toast.error(`Failed to connect: ${error}`);
    } finally {
      setIsLoading(false);
    }
  };

  const handleDisconnect = async () => {
    setIsLoading(true);
    try {
      await invoke('disconnect_port');
      await updateStatus();
      // Don't clear logs - preserve message history for user review
    } catch (error) {
      console.error('Failed to disconnect:', error);
    } finally {
      setIsLoading(false);
    }
  };

  const handleSendData = async () => {
    if (!sendText.trim() || !connectionStatus.is_connected) return;

    try {
      const textEncoding = getTextEncoding();

      // If checksum is enabled, we need to calculate and append it
      if (checksumConfig.type !== 'None') {
        // Convert input to bytes first
        let bytes: Uint8Array;
        if (sendFormat === 'Text') {
          // For checksum calculation with text, we use UTF-8 encoding in frontend
          // The actual encoding conversion happens in backend
          bytes = new TextEncoder().encode(sendText);
        } else {
          // Parse hex string
          const cleanHex = sendText.replace(/\s/g, '');
          if (cleanHex.length % 2 !== 0) {
            toast.warning('Hex string must have even number of characters');
            return;
          }
          const byteArray: number[] = [];
          for (let i = 0; i < cleanHex.length; i += 2) {
            const byte = parseInt(cleanHex.substr(i, 2), 16);
            if (isNaN(byte)) {
              toast.warning('Invalid hex characters');
              return;
            }
            byteArray.push(byte);
          }
          bytes = new Uint8Array(byteArray);
        }

        // Append checksum
        const bytesWithChecksum = appendChecksum(bytes, checksumConfig);

        // Convert back to hex string for sending (always send as hex when checksum is added)
        const dataToSend = Array.from(bytesWithChecksum)
          .map(b => b.toString(16).padStart(2, '0').toUpperCase())
          .join(' ');

        // Send as hex format when checksum is appended (encoding not needed for hex)
        await invoke('send_data', {
          data: dataToSend,
          format: 'Hex',
        });
      } else {
        // No checksum, send as-is with encoding
        await invoke('send_data', {
          data: sendText,
          format: sendFormat,
          encoding: sendFormat === 'Text' ? textEncoding : undefined,
        });
      }

      // Don't clear the input - keep the content for re-sending
      // Note: Logs are updated automatically via polling interval, no need to await here
    } catch (error) {
      console.error('Failed to send data:', error);
      toast.error(`Failed to send data: ${error}`);
    }
  };

  const handleClearLogs = async () => {
    if (eventPush) {
      await clearPushedLogs();
      return;
    }
    try {
      await invoke('clear_logs');
      setPolledLogs([]);
    } catch (error) {
      console.error('Failed to clear logs:', error);
    }
  };

  const handleExportLogs = async () => {
    try {
      // Get the log directory from backend (which has the correct platform-specific path)
      const logPath = await invoke<string>('get_log_directory');

      // Format timestamp for filename using configured timezone
      const timezone = loadTimezone();
      const timestamp = formatDateForFilename(new Date(), timezone);

      // Use "noport" if no port is connected, otherwise use the selected port name
      // Sanitize port name for filename (replace special characters)
      const portName = (selectedPort || 'noport').replace(/[\/\\:*?"<>|]/g, '_');

      // Use "export_" prefix to distinguish from auto-saved files
      const filename = `export_${portName}_${timestamp}.txt`;

      // Construct full path
      const fullPath = `${logPath}/${filename}`;

      // Pass timezone offset to backend for formatting timestamps in the exported file
      await invoke('export_logs', {
        filePath: fullPath,
        format: 'Txt',
        timezoneOffsetMinutes: timezone === 'System' ? -new Date().getTimezoneOffset() : getTimezoneOffsetMinutes(timezone),
      });

      toast.success(`Logs exported to ${fullPath}`);
    } catch (error) {
      console.error('Failed to export logs:', error);
      toast.error(`Failed to export logs: ${error}`);
    }
  };

  // Helper function to convert timezone string to offset in minutes
  const getTimezoneOffsetMinutes = (timezone: string): number => {
    if (timezone === 'UTC') return 0;

    const match = timezone.match(/^UTC([+-])(\d{1,2})(?::(\d{2}))?$/);
    if (!match) return 0;

    const sign = match[1] === '+' ? 1 : -1;
    const hours = parseInt(match[2], 10);
    const minutes = match[3] ? parseInt(match[3], 10) : 0;

    return sign * (hours * 60 + minutes);
  };

  // Helper function to append line ending to data
  const appendLineEnding = (data: string, lineEnding: LineEnding, isHex: boolean): string => {
    if (lineEnding === 'None') return data;

    const lineEndingMap: Record<string, string> = {
      '\\r': isHex ? '0D' : '\r',
      '\\n': isHex ? '0A' : '\n',
      '\\r\\n': isHex ? '0D 0A' : '\r\n',
    };

    const ending = lineEndingMap[lineEnding];
    if (!ending) return data;

    if (isHex) {
      return data.trim() ? `${data} ${ending}` : ending;
    }
    return data + ending;
  };

  // Handler for sending a single quick command
  const handleSendQuickCommand = async (content: string, isHex: boolean, lineEnding: LineEnding) => {
    if (!content.trim() || !connectionStatus.is_connected) return;

    try {
      const dataToSend = appendLineEnding(content, lineEnding, isHex);
      const format: DataFormat = isHex ? 'Hex' : 'Text';
      const textEncoding = getTextEncoding();

      await invoke('send_data', {
        data: dataToSend,
        format: format,
        encoding: !isHex ? textEncoding : undefined,
      });

      // Note: Logs are updated automatically via polling interval
    } catch (error) {
      console.error('Failed to send quick command:', error);
      toast.error(`Failed to send: ${error}`);
    }
  };

  // Handler for sending all selected quick commands
  const handleSendSelectedQuickCommands = async (commands: QuickCommand[]) => {
    if (commands.length === 0 || !connectionStatus.is_connected) return;

    try {
      const textEncoding = getTextEncoding();

      for (const command of commands) {
        const dataToSend = appendLineEnding(command.content, command.lineEnding, command.isHex);
        const format: DataFormat = command.isHex ? 'Hex' : 'Text';

        await invoke('send_data', {
          data: dataToSend,
          format: format,
          encoding: !command.isHex ? textEncoding : undefined,
        });

        // Small delay between commands to ensure proper sequencing
        await new Promise(resolve => setTimeout(resolve, 50));
      }

      // Note: Logs are updated automatically via polling interval
    } catch (error) {
      console.error('Failed to send selected commands:', error);
      toast.error(`Failed to send: ${error}`);
    }
  };

  return (
    <div className="h-screen flex flex-col" style={{ backgroundColor: colors.bgMain, color: colors.textPrimary }}>
      {/* Workbench Shell */}
      <div className="flex-1 flex overflow-hidden">
        {/* Far-Left IDE-Style Activity Rail */}
        <ActivityRail
          activeView={activeView}
          onSelectView={setActiveView}
          sidebarCollapsed={sidebarCollapsed}
          onToggleSidebar={toggleSidebarCollapse}
          onOpenSettings={() => setShowSettings(true)}
          pendingL0Count={omniSafety?.pending_l0_proposals.length ?? 0}
          openChannelCount={openOmniChannels.length}
          alertCount={triggerEvents.length}
        />

        {/* Context Sidebar (Serial Console configuration) */}
        {activeView === 'console' && !sidebarCollapsed && (
          <>
            <div
              className="flex flex-col relative z-20 transition-[width] duration-200 ease-out"
              style={{
                width: sidebarWidth,
                minWidth: sidebarWidth,
                backgroundColor: colors.bgSidebar,
                borderRight: `1px solid ${colors.borderDark}`,
                backdropFilter: 'blur(20px)',
              }}
            >
              {/* Header */}
              <div className="p-4 pt-5 flex items-start justify-between" style={{ borderBottom: `1px solid ${colors.borderLight}` }}>
                <div className="flex-1 min-w-0">
                  <h1 className="text-base font-bold tracking-wide truncate" style={{ color: colors.textPrimary }}>{t('app.title')}</h1>
                  <p className="text-xs mt-0.5" style={{ color: colors.textTertiary }}>{t('app.subtitle')}</p>
                </div>
                <div className="flex items-center gap-1 ml-2">
                  <TooltipProvider>
                    <Tooltip>
                      <TooltipTrigger asChild>
                        <Button
                          variant="ghost"
                          size="icon"
                          onClick={toggleSidebarCollapse}
                          className="h-7 w-7"
                          style={{ color: colors.textSecondary }}
                        >
                          <PanelLeftClose size={16} />
                        </Button>
                      </TooltipTrigger>
                      <TooltipContent>
                        <p>{t('sidebar.collapseSidebar')}</p>
                      </TooltipContent>
                    </Tooltip>
                  </TooltipProvider>
                  <TooltipProvider>
                    <Tooltip>
                      <TooltipTrigger asChild>
                        <Button
                          variant="ghost"
                          size="icon"
                          onClick={() => setShowSettings(true)}
                          className="h-7 w-7"
                          style={{ color: colors.textSecondary }}
                        >
                          <Settings size={16} />
                        </Button>
                      </TooltipTrigger>
                      <TooltipContent>
                        <p>{t('sidebar.settings')}</p>
                      </TooltipContent>
                    </Tooltip>
                  </TooltipProvider>
                </div>
              </div>

              {/* Port Selector */}
              <div className="p-4 overflow-hidden" style={{ borderBottom: `1px solid ${colors.borderLight}` }}>
                <PortSelector
                  ports={ports}
                  selectedPort={selectedPort}
                  onPortSelect={handlePortSelect}
                  onRefresh={loadPorts}
                  connectionStatus={connectionStatus}
                  onConnect={handleConnect}
                  onDisconnect={handleDisconnect}
                  isLoading={isLoading}
                />
              </div>

              {/* Configuration */}
              <div className="flex-1 overflow-y-auto scrollbar-thin">
                <ConfigPanel
                  config={config}
                  onChange={setConfig}
                  disabled={connectionStatus.is_connected}
                />
              </div>
            </div>

            {/* Sidebar Resize Handle */}
            <div
              className="w-1 hover:w-1 cursor-col-resize relative z-30 group"
              onMouseDown={handleSidebarResizeStart}
              style={{
                backgroundColor: isResizingSidebar ? colors.accent : 'transparent',
              }}
            >
              <div
                className="absolute inset-y-0 -left-1 -right-1 group-hover:bg-opacity-50 transition-colors"
                style={{
                  backgroundColor: isResizingSidebar ? colors.accent : 'transparent',
                }}
              />
              <div
                className="absolute inset-y-0 left-0 w-1 opacity-0 group-hover:opacity-100 transition-opacity"
                style={{ backgroundColor: colors.accent }}
              />
            </div>
          </>
        )}

        {/* Right Multi-View Workspace Column */}
        <div className="flex-1 flex flex-col min-w-0 overflow-hidden" style={{ backgroundColor: colors.bgMain }}>
          <ChannelTabBar
            activeView={activeView}
            onSelectView={setActiveView}
            legacyPortName={connectionStatus.port_name ?? (selectedPort || null)}
            legacyConnected={connectionStatus.is_connected}
            openOmniChannels={openOmniChannels}
            onCloseOmniChannel={handleCloseOmniChannel}
            policyVersion={omniSafety?.policy_version ?? 1}
            stateEpoch={omniSafety?.state_epoch ?? 0}
          />

          {activeView === 'console' && (
            <div ref={mainContentRef} className="flex-1 flex flex-col relative min-h-0" style={{ backgroundColor: colors.bgMain }}>
              {/* Log Viewer */}
              <div
                className="flex flex-col min-h-0"
                style={{
                  height: logViewerHeight !== null ? logViewerHeight : undefined,
                  flex: logViewerHeight !== null ? 'none' : `${DEFAULT_LOG_VIEWER_RATIO} 1 0%`,
                  minHeight: MIN_LOG_VIEWER_HEIGHT,
                }}
              >
                <LogViewer
                  logs={logs}
                  onClear={handleClearLogs}
                  onExport={handleExportLogs}
                  isConnected={connectionStatus.is_connected}
                />
              </div>

              {/* Vertical Resize Handle */}
              <div
                className="h-1 cursor-row-resize relative z-30 group"
                onMouseDown={handleVerticalResizeStart}
                style={{
                  backgroundColor: isResizingVertical ? colors.accent : colors.borderDark,
                }}
              >
                <div
                  className="absolute inset-x-0 -top-1 -bottom-1 group-hover:bg-opacity-50 transition-colors"
                  style={{
                    backgroundColor: isResizingVertical ? colors.accent : 'transparent',
                  }}
                />
                <div
                  className="absolute inset-x-0 top-0 h-1 opacity-0 group-hover:opacity-100 transition-opacity"
                  style={{ backgroundColor: colors.accent }}
                />
              </div>

              {/* Send Panel */}
              <div
                className="flex-1 shadow-[0_-4px_6px_-1px_rgba(0,0,0,0.2)] z-20"
                style={{
                  minHeight: sendPanelMinHeight,
                }}
              >
                <SendPanel
                  value={sendText}
                  onChange={setSendText}
                  format={sendFormat}
                  onFormatChange={setSendFormat}
                  onSend={handleSendData}
                  isConnected={connectionStatus.is_connected}
                  config={config}
                  checksumConfig={checksumConfig}
                  onChecksumConfigChange={setChecksumConfig}
                  quickCommandLists={quickCommandLists}
                  currentQuickCommandListId={currentQuickCommandListId}
                  onQuickCommandListsChange={setQuickCommandLists}
                  onCurrentQuickCommandListChange={setCurrentQuickCommandListId}
                  onSendQuickCommand={handleSendQuickCommand}
                  onSendSelectedQuickCommands={handleSendSelectedQuickCommands}
                  onMinHeightChange={setSendPanelMinHeight}
                />
              </div>
            </div>
          )}

          {activeView === 'protocol' && (
            <ProtocolWorkspace
              logs={logs}
              template={protocolTemplate}
              onTemplateChange={setProtocolTemplate}
              customSchema={customBinarySchema}
              onCustomSchemaChange={setCustomBinarySchema}
              autoResponseEnabled={autoResponseEnabled}
              onAutoResponseEnabledChange={setAutoResponseEnabled}
              autoResponseRules={autoResponseRules}
              onAutoResponseRulesChange={setAutoResponseRules}
              isConnected={connectionStatus.is_connected}
            />
          )}

          {activeView === 'plotter' && (
            <PlotterWorkspace
              logs={logs}
              template={protocolTemplate}
              customSchema={customBinarySchema}
            />
          )}

          {activeView === 'triggers' && (
            <TriggersWorkspace
              rules={triggerRules}
              onRulesChange={setTriggerRules}
              events={triggerEvents}
              onClearEvents={() => setTriggerEvents([])}
              onChannelsChanged={refreshOmniState}
            />
          )}

          {activeView === 'transports' && (
            <TransportsWorkspace
              openChannels={openOmniChannels}
              onChannelsChanged={refreshOmniState}
            />
          )}

          {activeView === 'safety' && (
            <SafetyCockpit
              safety={omniSafety}
              openChannels={openOmniChannels}
              onRefresh={refreshOmniState}
            />
          )}

          {activeView === 'blackbox' && <BlackboxWorkspace />}
        </div>
      </div>

      {/* Status Bar */}
      <StatusBar
        connectionStatus={connectionStatus}
        selectedPort={selectedPort}
        config={config}
      />

      {/* Settings Modal */}
      <SettingsModal open={showSettings} onOpenChange={setShowSettings} />

      {/* Toast Notifications */}
      <Toaster />
    </div>
  );
}

export default App;