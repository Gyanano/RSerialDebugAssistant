//! Extensible Workbench View Registry.
//!
//! Adding a future capability (e.g., Waveform Plotter, CAN DBC Inspector, Automation Flow Editor)
//! only requires registering a new entry here and mounting its workspace component.

export type WorkbenchViewId =
  | 'console'
  | 'protocol'
  | 'plotter'
  | 'triggers'
  | 'transports'
  | 'safety'
  | 'blackbox';

export interface WorkbenchViewDescriptor {
  id: WorkbenchViewId;
  label: string;
  shortLabel: string;
  description: string;
  /** Whether this view uses the left resizable context sidebar. */
  hasSidebar: boolean;
}

export const WORKBENCH_VIEWS: WorkbenchViewDescriptor[] = [
  {
    id: 'console',
    label: 'Serial & Channel Console',
    shortLabel: 'Console',
    description: 'Real-time TX/RX log viewer, framing, checksums, and quick commands',
    hasSidebar: true,
  },
  {
    id: 'protocol',
    label: 'Protocol Parser & Auto-Response',
    shortLabel: 'Protocol',
    description: 'Modbus RTU/ASCII, custom binary frame decoder, field extraction, and auto-replies',
    hasSidebar: false,
  },
  {
    id: 'plotter',
    label: 'Waveform Plotter & Playback',
    shortLabel: 'Plotter',
    description: '60fps multi-channel Canvas oscilloscope, session recording/replay, and PNG/CSV export',
    hasSidebar: false,
  },
  {
    id: 'triggers',
    label: 'Triggers, Alerts & Virtual Loopback',
    shortLabel: 'Triggers',
    description: 'Pattern and threshold alerts plus zero-hardware virtual port loopback tester',
    hasSidebar: false,
  },
  {
    id: 'transports',
    label: 'Multi-Transport Hub',
    shortLabel: 'Transports',
    description: 'Discover and manage UART, TCP, UDP, CAN, and BLE GATT channels',
    hasSidebar: false,
  },
  {
    id: 'safety',
    label: 'Safety Governance (L0/L1/L2)',
    shortLabel: 'Safety',
    description: 'L0 Propose-then-Sign approvals, L1 Monotonic Ratchet, L2 Sandbox & Human Preemption',
    hasSidebar: false,
  },
  {
    id: 'blackbox',
    label: 'Blackbox & MCP Hub',
    shortLabel: 'Blackbox',
    description: 'Flight-recorder ring snapshots, JSON export, and AI Agent MCP stdio setup',
    hasSidebar: false,
  },
];
