import React, { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import {
  Check,
  Eye,
  Layers,
  Minus,
  Monitor,
  Plus,
  RefreshCw,
  ShieldBan,
  Sliders,
  Sparkles,
  X,
} from 'lucide-react';
import type { RunningAppInfo, RuntimeStatus, ZenConfig } from './types';

const DEFAULT_CONFIG: ZenConfig = {
  enabled: true,
  mode: 'backdrop',
  dimPercent: 55,
  dimColor: '#06080D',
  cornerRadius: 12,
  multiMonitorMode: 'all',
  dimOnDesktop: false,
  windhawkTaskbarSafe: true,
  pauseOnFullscreen: true,
  smoothFade: true,
  keepSplitAppsBright: true,
  startOnBoot: true,
  excludedApps: ['snippingtool.exe', 'screenclippinghost.exe'],
};

const COLOR_PRESETS = [
  { label: 'Obsidian', hex: '#06080D' },
  { label: 'OLED Black', hex: '#000000' },
  { label: 'Midnight', hex: '#0B101D' },
  { label: 'Warm Ink', hex: '#14100E' },
];

export default function App() {
  const [config, setConfig] = useState<ZenConfig>(DEFAULT_CONFIG);
  const [status, setStatus] = useState<RuntimeStatus>({
    active: true,
    stateLabel: 'Initializing',
    activeExe: '',
    activeTitle: '',
    taskbarDetected: false,
    monitors: [],
  });
  const [runningApps, setRunningApps] = useState<RunningAppInfo[]>([]);
  const [customExe, setCustomExe] = useState('');

  const refreshRunningApps = useCallback(() => {
    invoke<RunningAppInfo[]>('get_running_apps')
      .then(setRunningApps)
      .catch(() => {});
  }, []);

  useEffect(() => {
    invoke<ZenConfig>('get_config').then(setConfig).catch(() => {});
    invoke<RuntimeStatus>('get_status').then(setStatus).catch(() => {});
    refreshRunningApps();

    const unlistenCfg = listen<ZenConfig>('zenfocus://config', (e) => {
      setConfig(e.payload);
    });
    const unlistenStatus = listen<RuntimeStatus>('zenfocus://status', (e) => {
      setStatus(e.payload);
    });

    return () => {
      unlistenCfg.then((fn) => fn());
      unlistenStatus.then((fn) => fn());
    };
  }, [refreshRunningApps]);

  const patchConfig = useCallback((patch: Partial<ZenConfig>) => {
    setConfig((prev) => {
      const next = { ...prev, ...patch };
      invoke<ZenConfig>('set_config', { config: next }).catch(() => {});
      return next;
    });
  }, []);

  const addExcludedApp = (exe: string) => {
    const normalized = exe.trim().toLowerCase();
    if (!normalized) return;
    const withExt = normalized.endsWith('.exe') ? normalized : `${normalized}.exe`;
    if (config.excludedApps.includes(withExt)) return;
    patchConfig({ excludedApps: [...config.excludedApps, withExt] });
    setCustomExe('');
  };

  const removeExcludedApp = (exe: string) => {
    patchConfig({
      excludedApps: config.excludedApps.filter((item) => item !== exe),
    });
  };

  const statusTone = !config.enabled ? '' : status.active ? 'ok' : 'paused';

  return (
    <div className="zf-shell">
      <header className="zf-titlebar" data-tauri-drag-region>
        <div className="zf-brand" data-tauri-drag-region>
          <div className="zf-brand-mark">
            <Sparkles size={13} />
          </div>
          <span>ZenFocus</span>
          <span className={`zf-pill ${statusTone}`}>
            <span className="zf-dot" />
            <span>{status.stateLabel}</span>
          </span>
        </div>

        <div className="zf-win-actions">
          <button
            className="zf-win-btn"
            title="Minimize"
            onClick={() => getCurrentWindow().minimize()}
          >
            <Minus size={14} />
          </button>
          <button
            className="zf-win-btn"
            title="Hide to tray (keeps dimming active)"
            onClick={() => invoke('hide_to_tray')}
          >
            <X size={14} />
          </button>
        </div>
      </header>

      <main className="zf-body">
        {/* Master Control */}
        <section className="zf-card">
          <div className="zf-card-head">
            <div>
              <div className="zf-card-title">
                <Eye size={15} />
                <span>Target Mode Dimming</span>
              </div>
              <p className="zf-muted">
                Toggle anytime with <span className="zf-kbd">Win + Shift + Z</span> or{' '}
                <span className="zf-kbd">Ctrl + Alt + Z</span>
              </p>
            </div>
            <button
              className={`zf-btn ${config.enabled ? 'primary' : ''}`}
              onClick={() => invoke<ZenConfig>('toggle_enabled').then(setConfig)}
            >
              {config.enabled ? 'Enabled' : 'Paused'}
            </button>
          </div>
          {status.activeExe && (
            <div className="zf-secondary">
              Focused: <span className="zf-exe">{status.activeExe}</span>{' '}
              {status.activeTitle ? `— ${status.activeTitle}` : ''}
            </div>
          )}
        </section>

        {/* Dimming Engine Mode */}
        <section className="zf-card">
          <div className="zf-card-title">
            <Layers size={15} />
            <span>Dimming Layer Mode</span>
          </div>
          <div className="zf-seg-grid">
            <button
              className={`zf-seg-card ${config.mode === 'backdrop' ? 'active' : ''}`}
              onClick={() => patchConfig({ mode: 'backdrop' })}
            >
              <div className="zf-seg-title">
                <span>Z-Order Backdrop</span>
                {config.mode === 'backdrop' && <Check size={14} />}
              </div>
              <span className="zf-seg-desc">
                Sits directly behind the active window so glass/acrylic apps stay crisp and readable.
              </span>
            </button>

            <button
              className={`zf-seg-card ${config.mode === 'cutout' ? 'active' : ''}`}
              onClick={() => patchConfig({ mode: 'cutout' })}
            >
              <div className="zf-seg-title">
                <span>DWM Cutout</span>
                {config.mode === 'cutout' && <Check size={14} />}
              </div>
              <span className="zf-seg-desc">
                Topmost scrim behind taskbar with a DPI-scaled rounded cutout around the active app.
              </span>
            </button>
          </div>

          {config.mode === 'cutout' && (
            <div>
              <div className="zf-slider-row">
                <span className="zf-secondary">Cutout Corner Radius</span>
                <span className="zf-muted">{config.cornerRadius} px</span>
              </div>
              <input
                type="range"
                min={0}
                max={24}
                step={2}
                value={config.cornerRadius}
                onChange={(e) => patchConfig({ cornerRadius: Number(e.target.value) })}
                className="zf-slider"
              />
            </div>
          )}
        </section>

        {/* Appearance: Depth & Tint */}
        <section className="zf-card">
          <div className="zf-card-title">
            <Sliders size={15} />
            <span>Dim Depth &amp; Tint</span>
          </div>

          <div>
            <div className="zf-slider-row">
              <span className="zf-secondary">Dim Strength</span>
              <span className="zf-muted">{config.dimPercent}%</span>
            </div>
            <input
              type="range"
              min={10}
              max={90}
              step={5}
              value={config.dimPercent}
              onChange={(e) => patchConfig({ dimPercent: Number(e.target.value) })}
              className="zf-slider"
            />
          </div>

          <div className="zf-swatch-row">
            {COLOR_PRESETS.map((preset) => (
              <button
                key={preset.hex}
                className={`zf-swatch ${
                  config.dimColor.toUpperCase() === preset.hex.toUpperCase() ? 'active' : ''
                }`}
                onClick={() => patchConfig({ dimColor: preset.hex })}
              >
                <span className="zf-swatch-dot" style={{ background: preset.hex }} />
                <span>{preset.label}</span>
              </button>
            ))}
          </div>
        </section>

        {/* Multi-Monitor & Shell Behavior */}
        <section className="zf-card">
          <div className="zf-card-head">
            <div className="zf-card-title">
              <Monitor size={15} />
              <span>Multi-Monitor &amp; Shell</span>
            </div>
            <span className="zf-muted">
              {status.monitors.length} {status.monitors.length === 1 ? 'display' : 'displays'} ·{' '}
              {status.taskbarDetected ? 'Taskbar locked' : 'No taskbar'}
            </span>
          </div>

          <div className="zf-seg-grid">
            <button
              className={`zf-seg-card ${config.multiMonitorMode === 'all' ? 'active' : ''}`}
              onClick={() => patchConfig({ multiMonitorMode: 'all' })}
            >
              <div className="zf-seg-title">
                <span>All Monitors</span>
                {config.multiMonitorMode === 'all' && <Check size={14} />}
              </div>
              <span className="zf-seg-desc">Dim every display except the focused window.</span>
            </button>

            <button
              className={`zf-seg-card ${config.multiMonitorMode === 'active-only' ? 'active' : ''}`}
              onClick={() => patchConfig({ multiMonitorMode: 'active-only' })}
            >
              <div className="zf-seg-title">
                <span>Active Monitor Only</span>
                {config.multiMonitorMode === 'active-only' && <Check size={14} />}
              </div>
              <span className="zf-seg-desc">Leave secondary monitors undimmed.</span>
            </button>
          </div>

          <label className="zf-toggle-row">
            <div>
              <div className="zf-secondary">Launch on Windows Startup</div>
              <div className="zf-muted">Start ZenFocus minimized in the system tray when you sign in</div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={config.startOnBoot}
              className={`zf-switch ${config.startOnBoot ? 'on' : ''}`}
              onClick={() => patchConfig({ startOnBoot: !config.startOnBoot })}
            />
          </label>

          <label className="zf-toggle-row">
            <div>
              <div className="zf-secondary">Smart Split-Screen Focus</div>
              <div className="zf-muted">Keep side-by-side snapped apps undimmed while dimming everything else</div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={config.keepSplitAppsBright}
              className={`zf-switch ${config.keepSplitAppsBright ? 'on' : ''}`}
              onClick={() => patchConfig({ keepSplitAppsBright: !config.keepSplitAppsBright })}
            />
          </label>

          <label className="zf-toggle-row">
            <div>
              <div className="zf-secondary">Windhawk Floating-Pill Taskbar Safe</div>
              <div className="zf-muted">Keep Shell_TrayWnd and transparent margins above the dimmer</div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={config.windhawkTaskbarSafe}
              className={`zf-switch ${config.windhawkTaskbarSafe ? 'on' : ''}`}
              onClick={() => patchConfig({ windhawkTaskbarSafe: !config.windhawkTaskbarSafe })}
            />
          </label>

          <label className="zf-toggle-row">
            <div>
              <div className="zf-secondary">Dim Desktop Wallpaper</div>
              <div className="zf-muted">Keep dimming active when clicking the desktop</div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={config.dimOnDesktop}
              className={`zf-switch ${config.dimOnDesktop ? 'on' : ''}`}
              onClick={() => patchConfig({ dimOnDesktop: !config.dimOnDesktop })}
            />
          </label>

          <label className="zf-toggle-row">
            <div>
              <div className="zf-secondary">Auto-Pause on Fullscreen</div>
              <div className="zf-muted">Suspend dimming for fullscreen games or video</div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={config.pauseOnFullscreen}
              className={`zf-switch ${config.pauseOnFullscreen ? 'on' : ''}`}
              onClick={() => patchConfig({ pauseOnFullscreen: !config.pauseOnFullscreen })}
            />
          </label>

          <label className="zf-toggle-row">
            <div>
              <div className="zf-secondary">Smooth Fade Transitions</div>
              <div className="zf-muted">Interpolate opacity when toggling or pausing</div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={config.smoothFade}
              className={`zf-switch ${config.smoothFade ? 'on' : ''}`}
              onClick={() => patchConfig({ smoothFade: !config.smoothFade })}
            />
          </label>
        </section>

        {/* Excluded Apps */}
        <section className="zf-card">
          <div className="zf-card-head">
            <div className="zf-card-title">
              <ShieldBan size={15} />
              <span>Excluded Apps</span>
            </div>
            <button className="zf-btn" onClick={refreshRunningApps}>
              <RefreshCw size={13} />
              <span>Refresh</span>
            </button>
          </div>
          <p className="zf-muted">
            Dimming pauses automatically when any of these executables is in focus.
          </p>

          <form
            className="zf-input-row"
            onSubmit={(e) => {
              e.preventDefault();
              addExcludedApp(customExe);
            }}
          >
            <input
              className="zf-input"
              placeholder="Add process name (e.g. obs64.exe)"
              value={customExe}
              onChange={(e) => setCustomExe(e.target.value)}
            />
            <button type="submit" className="zf-btn">
              <Plus size={14} />
              <span>Add</span>
            </button>
          </form>

          {config.excludedApps.length > 0 && (
            <div className="zf-chip-list">
              {config.excludedApps.map((exe) => (
                <span key={exe} className="zf-app-chip">
                  <span>{exe}</span>
                  <button
                    type="button"
                    title={`Remove ${exe}`}
                    onClick={() => removeExcludedApp(exe)}
                  >
                    <X size={12} />
                  </button>
                </span>
              ))}
            </div>
          )}

          {runningApps.length > 0 && (
            <div className="zf-running-list">
              {runningApps
                .filter((a) => !config.excludedApps.includes(a.exeName))
                .slice(0, 12)
                .map((app) => (
                  <div key={app.exeName} className="zf-running-item">
                    <div className="zf-running-meta">
                      <span className="zf-exe">{app.exeName}</span>
                      <span className="zf-title-trunc">{app.title}</span>
                    </div>
                    <button
                      type="button"
                      className="zf-btn"
                      onClick={() => addExcludedApp(app.exeName)}
                    >
                      <Plus size={12} />
                      <span>Exclude</span>
                    </button>
                  </div>
                ))}
            </div>
          )}
        </section>
      </main>
    </div>
  );
}
