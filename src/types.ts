export type DimMode = 'backdrop' | 'cutout';
export type MultiMonitorMode = 'all' | 'active-only';

export interface ZenConfig {
  enabled: boolean;
  mode: DimMode;
  dimPercent: number;
  dimColor: string;
  cornerRadius: number;
  multiMonitorMode: MultiMonitorMode;
  dimOnDesktop: boolean;
  windhawkTaskbarSafe: boolean;
  pauseOnFullscreen: boolean;
  smoothFade: boolean;
  keepSplitAppsBright: boolean;
  startOnBoot: boolean;
  excludedApps: string[];
}

export interface MonitorInfo {
  index: number;
  left: number;
  top: number;
  width: number;
  height: number;
  isPrimary: boolean;
}

export interface RuntimeStatus {
  active: boolean;
  stateLabel: string;
  activeExe: string;
  activeTitle: string;
  taskbarDetected: boolean;
  monitors: MonitorInfo[];
}

export interface RunningAppInfo {
  exeName: string;
  title: string;
}
