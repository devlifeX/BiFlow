import { create } from "zustand";
import { desktop } from "../api/desktop";
import { siteInput } from "../lib/host";
import { missingConnectRequirements } from "../lib/connectRequirements";
import {
  failedSideTunnelClients,
  INITIAL_SIDE_TUNNEL_CONNECT_TIMEOUT,
  nextSideTunnelRetryTimeout,
  type SideTunnelConnectTimeout,
} from "../lib/sideTunnelConnect";
import { ACTION_TIMEOUT_MS, controlsLocked } from "../lib/lifecycle";
import type {
  AppConfig,
  BootstrapResult,
  ClientConfig,
  CloudRulesStatus,
  DefaultRoute,
  DependencyStatus,
  DiagnosticsReport,
  DirectRulesDocument,
  InstallGuide,
  NetworkStatus,
  StackSnapshot,
  TrafficTotals,
  UpdateProgress,
  UpdateStatus,
} from "../api/models";
import {
  canAddPreset,
  createClientInstance,
  sanitizeDefaultRoute,
} from "../lib/clients";
import { presetById, type PresetId } from "../lib/presets";
import {
  settingsAffectLiveMihomo,
  stackNeedsSettingsApply,
  type SettingsApplyNotice,
} from "../lib/settingsApply";

export type Page =
  | "dashboard"
  | "rules"
  | "clients"
  | "diagnostics"
  | "settings"
  | "about";

export type ToastTone = "success" | "info" | "danger";

export interface Toast {
  id: number;
  text: string;
  tone: ToastTone;
}

const TOAST_MS = 2_800;

const initialUpdateProgress = (): UpdateProgress => ({
  phase: "idle",
  percent: null,
  version: null,
  error: null,
  app_available: false,
  rules_available: false,
  thirdparty_available: false,
});

interface AppStore {
  loading: boolean;
  actionPending: boolean;
  installingId: string | null;
  page: Page;
  /** Last selected tab per page, so returning to a page keeps its tab and
   * other screens (tray, links) can open a page on a specific tab. */
  pageTabs: Partial<Record<Page, string>>;
  toast: Toast | null;
  boot: BootstrapResult | null;
  snapshot: StackSnapshot | null;
  settings: AppConfig | null;
  rules: DirectRulesDocument | null;
  cloudRules: CloudRulesStatus | null;
  dependencies: DependencyStatus[];
  networkStatus: NetworkStatus | null;
  networkRefreshing: boolean;
  trafficTotals: TrafficTotals;
  trafficRefreshing: boolean;
  diagnostics: DiagnosticsReport | null;
  error: string | null;
  installGuide: InstallGuide | null;
  update: UpdateProgress;
  setPage: (page: Page, tab?: string) => void;
  setPageTab: (page: Page, tab: string) => void;
  showToast: (text: string, tone?: ToastTone) => void;
  dismissToast: () => void;
  initialize: () => Promise<() => void>;
  toggleConnection: () => Promise<void>;
  pauseConnection: () => Promise<void>;
  resumeConnection: () => Promise<void>;
  cancel: () => Promise<void>;
  saveSettings: (draft: AppConfig) => Promise<boolean>;
  addRule: (input: string) => Promise<void>;
  pinRoute: (input: string, outbound: string) => Promise<void>;
  setApplicationRoute: (processName: string, outbound: string) => Promise<void>;
  removeApplicationRoute: (processName: string) => Promise<void>;
  createList: (name: string, outbound: string) => Promise<void>;
  renameList: (id: string, name: string) => Promise<void>;
  deleteList: (id: string) => Promise<void>;
  setListOutbound: (id: string, outbound: string) => Promise<void>;
  pinToList: (input: string, listId: string) => Promise<void>;
  discardClientPins: (id: string) => Promise<void>;
  reassignClientPins: (from: string, to: string) => Promise<void>;
  addClient: (preset: PresetId) => Promise<boolean>;
  deleteClient: (id: string, moveTo?: string) => Promise<boolean>;
  setClientEnabled: (id: string, enabled: boolean) => Promise<void>;
  setClientAllowDirectWhenDown: (id: string, allow: boolean) => Promise<void>;
  updateClient: (id: string, config: ClientConfig) => Promise<void>;
  setDefaultRoute: (route: DefaultRoute) => Promise<void>;
  routeFallbackNotice: string | null;
  settingsApplyNotice: SettingsApplyNotice | null;
  clearRouteFallbackNotice: () => void;
  dismissSettingsApplyNotice: () => void;
  applyPendingSettings: () => Promise<void>;
  revertPendingSettings: () => Promise<void>;
  removeRule: (input: string) => Promise<void>;
  refreshRules: () => Promise<void>;
  syncCloudRules: () => Promise<void>;
  refreshNetworkStatus: () => Promise<void>;
  refreshTrafficTotals: () => Promise<void>;
  installDependency: (id: string) => Promise<void>;
  installHelper: () => Promise<void>;
  runDiagnostics: () => Promise<void>;
  applyUpdateProgress: (progress: UpdateProgress) => void;
  checkForUpdate: () => Promise<void>;
  installUpdate: () => Promise<void>;
  retryUpdate: () => Promise<void>;
  openRepository: () => Promise<void>;
  clearError: () => void;
  clearInstallGuide: () => void;
  sideTunnelLastTimeout: SideTunnelConnectTimeout | null;
  retrySideTunnelConnect: () => Promise<void>;
  connectClient: (id: string) => Promise<void>;
  disconnectClient: (id: string) => Promise<void>;
  clientActionError: { id: string; message: string } | null;
}

function message(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  return "An unexpected error occurred";
}

async function ensureRequiredServices(
  get: () => AppStore,
  set: (partial: Partial<AppStore>) => void,
): Promise<void> {
  const missing = missingConnectRequirements(
    get().snapshot,
    get().dependencies,
  );
  for (const id of missing) {
    if (id === "helper") {
      set({ installingId: "helper" });
      await desktop.installHelper();
      const snapshot = await desktop.getSnapshot();
      set({ snapshot });
      if (
        snapshot.helper.phase === "unavailable" ||
        snapshot.helper.phase === "error"
      ) {
        throw new Error(
          "privileged helper is still unavailable after installation",
        );
      }
      continue;
    }
    set({ installingId: id });
    const result = await desktop.installDependency(id);
    const dependencies = await desktop.listDependencies();
    set({
      dependencies,
      installGuide: result.installed ? null : result.guide,
    });
    if (!result.installed) {
      throw new Error(`${id} installation did not complete`);
    }
  }
  set({ installingId: null });
}

export const useAppStore = create<AppStore>((set, get) => ({
  loading: true,
  actionPending: false,
  installingId: null,
  page: "dashboard",
  pageTabs: {},
  toast: null,
  boot: null,
  snapshot: null,
  settings: null,
  rules: null,
  cloudRules: null,
  dependencies: [],
  networkStatus: null,
  networkRefreshing: false,
  trafficTotals: { sent: 0, received: 0 },
  trafficRefreshing: false,
  diagnostics: null,
  error: null,
  routeFallbackNotice: null,
  settingsApplyNotice: null,
  installGuide: null,
  update: initialUpdateProgress(),
  sideTunnelLastTimeout: null,
  clientActionError: null,
  setPage: (page, tab) => {
    // About lives in Settings now; keep the old page id working for the
    // tray menu and any stored navigation.
    const target: Page = page === "about" ? "settings" : page;
    const targetTab = page === "about" ? "about" : tab;
    set((state) => ({
      page: target,
      pageTabs: targetTab
        ? { ...state.pageTabs, [target]: targetTab }
        : state.pageTabs,
    }));
  },
  setPageTab: (page, tab) =>
    set((state) => ({ pageTabs: { ...state.pageTabs, [page]: tab } })),
  showToast: (text, tone = "success") => {
    const id = Date.now();
    set({ toast: { id, text, tone } });
    window.setTimeout(() => {
      if (get().toast?.id === id) set({ toast: null });
    }, TOAST_MS);
  },
  dismissToast: () => set({ toast: null }),
  initialize: async () => {
    try {
      const boot = await desktop.bootstrap();
      set({
        loading: false,
        boot,
        snapshot: boot.snapshot,
        settings: boot.settings,
        rules: boot.direct_rules,
        cloudRules: boot.cloud_rules,
        dependencies: boot.dependencies,
        networkStatus: boot.network_status,
        update: initialUpdateProgress(),
      });
      void get().refreshNetworkStatus();
      void get().refreshTrafficTotals();
      const unsubscribeSnapshot = await desktop.subscribe((snapshot) => {
        set({
          snapshot,
          actionPending: snapshot.busy != null,
          settingsApplyNotice:
            snapshot.phase === "stopped" ? null : get().settingsApplyNotice,
          sideTunnelLastTimeout:
            snapshot.phase === "stopped" || snapshot.phase === "uninitialized"
              ? null
              : get().sideTunnelLastTimeout,
        });
        void get().refreshTrafficTotals();
      });
      const unsubscribeUpdate = await desktop.subscribeUpdateProgress(
        (progress) => {
          get().applyUpdateProgress(progress);
        },
      );
      return () => {
        unsubscribeSnapshot();
        unsubscribeUpdate();
      };
    } catch (error) {
      set({ loading: false, error: message(error) });
      return () => undefined;
    }
  },
  toggleConnection: async () => {
    const snapshot = get().snapshot;
    if (!snapshot || controlsLocked(snapshot, get().actionPending)) return;
    set({ actionPending: true, error: null, installGuide: null });
    const timeout = window.setTimeout(() => {
      const current = get().snapshot;
      if (get().actionPending) {
        set({
          actionPending: false,
          installingId: null,
          error: "The connection operation timed out.",
          snapshot: current ? { ...current, busy: null } : current,
        });
      }
    }, ACTION_TIMEOUT_MS);
    try {
      if (
        snapshot.phase === "running" ||
        snapshot.phase === "degraded" ||
        snapshot.phase === "paused"
      ) {
        await desktop.stop();
      } else {
        await ensureRequiredServices(get, set);
        await desktop.start(INITIAL_SIDE_TUNNEL_CONNECT_TIMEOUT);
        set({ sideTunnelLastTimeout: INITIAL_SIDE_TUNNEL_CONNECT_TIMEOUT });
      }
    } catch (error) {
      set({
        actionPending: false,
        installingId: null,
        error: message(error),
      });
    } finally {
      window.clearTimeout(timeout);
    }
  },
  pauseConnection: async () => {
    if (controlsLocked(get().snapshot, get().actionPending)) return;
    set({ actionPending: true, error: null });
    try {
      await desktop.pause();
    } catch (error) {
      set({ actionPending: false, error: message(error) });
    }
  },
  resumeConnection: async () => {
    if (controlsLocked(get().snapshot, get().actionPending)) return;
    set({ actionPending: true, error: null });
    try {
      await desktop.resume();
    } catch (error) {
      set({ actionPending: false, error: message(error) });
    }
  },
  cancel: async () => {
    const operationId = get().snapshot?.operation_id;
    if (operationId) await desktop.cancel(operationId);
  },
  saveSettings: async (draft) => {
    const current = get().settings;
    if (!current) return false;
    set({ actionPending: true, error: null });
    try {
      const sanitized = sanitizeDefaultRoute(draft);
      const fallback =
        draft.default_route.kind === "client" &&
        sanitized.default_route.kind === "direct";
      const settings = await desktop.saveSettings(sanitized, current.revision);
      const existing = get().settingsApplyNotice;
      const needsApply =
        stackNeedsSettingsApply(get().snapshot?.phase) &&
        settingsAffectLiveMihomo(current, settings);
      set({
        settings,
        actionPending: false,
        routeFallbackNotice: fallback ? "defaultRouteFallback" : null,
        settingsApplyNotice: needsApply
          ? { previous: existing?.previous ?? current }
          : existing,
      });
      return true;
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      return false;
    }
  },
  addRule: async (input) => {
    const rules = get().rules;
    if (!rules) return;
    const host = siteInput(input);
    if (!host) return;
    set({ actionPending: true, error: null });
    try {
      const next = await desktop.addRule(host, rules.revision);
      set({ rules: next, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      throw error;
    }
  },
  pinRoute: async (input, outbound) => {
    const rules = get().rules;
    if (!rules) return;
    const host = siteInput(input);
    if (!host) return;
    set({ actionPending: true, error: null });
    try {
      const next = await desktop.pinRoute(host, outbound, rules.revision);
      set({ rules: next, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      throw error;
    }
  },
  setApplicationRoute: async (processName, outbound) => {
    const rules = get().rules;
    if (!rules) return;
    set({ actionPending: true, error: null });
    try {
      const next = await desktop.setApplicationRoute(
        processName,
        outbound,
        rules.revision,
      );
      set({ rules: next, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      throw error;
    }
  },
  removeApplicationRoute: async (processName) => {
    const rules = get().rules;
    if (!rules) return;
    set({ actionPending: true, error: null });
    try {
      const next = await desktop.removeApplicationRoute(
        processName,
        rules.revision,
      );
      set({ rules: next, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      throw error;
    }
  },
  createList: async (name, outbound) => {
    const rules = get().rules;
    if (!rules) return;
    set({ actionPending: true, error: null });
    try {
      const next = await desktop.createRuleList(name, outbound, rules.revision);
      set({ rules: next, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      throw error;
    }
  },
  renameList: async (id, name) => {
    const rules = get().rules;
    if (!rules) return;
    set({ actionPending: true, error: null });
    try {
      const next = await desktop.renameRuleList(id, name, rules.revision);
      set({ rules: next, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      throw error;
    }
  },
  deleteList: async (id) => {
    const rules = get().rules;
    if (!rules) return;
    set({ actionPending: true, error: null });
    try {
      const next = await desktop.deleteRuleList(id, rules.revision);
      set({ rules: next, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      throw error;
    }
  },
  setListOutbound: async (id, outbound) => {
    const rules = get().rules;
    if (!rules) return;
    set({ actionPending: true, error: null });
    try {
      const next = await desktop.setRuleListOutbound(
        id,
        outbound,
        rules.revision,
      );
      set({ rules: next, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      throw error;
    }
  },
  pinToList: async (input, listId) => {
    const rules = get().rules;
    if (!rules) return;
    const host = siteInput(input);
    if (!host) return;
    set({ actionPending: true, error: null });
    try {
      const next = await desktop.pinToRuleList(host, listId, rules.revision);
      set({ rules: next, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      throw error;
    }
  },
  discardClientPins: async (id) => {
    const rules = get().rules;
    if (!rules) return;
    set({ actionPending: true, error: null });
    try {
      const next = await desktop.discardClientPins(id, rules.revision);
      set({ rules: next, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      throw error;
    }
  },
  reassignClientPins: async (from, to) => {
    const rules = get().rules;
    if (!rules) return;
    set({ actionPending: true, error: null });
    try {
      const next = await desktop.reassignClientPins(from, to, rules.revision);
      set({ rules: next, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      throw error;
    }
  },
  addClient: async (preset) => {
    const current = get().settings;
    if (!current) return false;
    if (!canAddPreset(preset, current.clients)) {
      set({ error: "that client is already added or is not available yet" });
      return false;
    }
    const instance = createClientInstance(preset);
    const next = {
      ...current,
      clients: [...current.clients, instance],
    };
    if (!(await get().saveSettings(next))) return false;
    // Every client starts with its own named list so the pin flow has an
    // obvious destination. Best-effort: the client itself is already saved.
    try {
      await get().createList(presetById(preset).title, instance.id);
    } catch {
      // The registry stays usable without the list; the user can add one.
    }
    return true;
  },
  deleteClient: async (id, moveTo) => {
    const current = get().settings;
    if (!current || !current.clients.some((client) => client.id === id)) {
      return false;
    }
    const updated = await get().saveSettings({
      ...current,
      clients: current.clients.filter((client) => client.id !== id),
    });
    if (!updated) return false;
    try {
      if (moveTo) {
        await get().reassignClientPins(id, moveTo);
      } else {
        await get().discardClientPins(id);
      }
      return true;
    } catch (error) {
      // Restore the client if its dependent pin mutation failed. Use the new
      // revision from the successful removal write to avoid stale-revision
      // conflicts while compensating.
      const afterRemoval = get().settings;
      const restored = afterRemoval
        ? await get().saveSettings({
            ...afterRemoval,
            clients: current.clients,
          })
        : false;
      set({
        error: restored
          ? `Client was restored because its routes could not be updated: ${message(error)}`
          : `Client restoration also failed after route update failed: ${message(error)}. Reload settings before retrying.`,
      });
      return false;
    }
  },
  setClientEnabled: async (id, enabled) => {
    const current = get().settings;
    if (!current) return;
    const next = {
      ...current,
      clients: current.clients.map((client) =>
        client.id === id ? { ...client, enabled } : client,
      ),
    };
    await get().saveSettings(next);
  },
  setClientAllowDirectWhenDown: async (id, allow) => {
    const current = get().settings;
    if (!current) return;
    const next = {
      ...current,
      clients: current.clients.map((client) =>
        client.id === id
          ? { ...client, allow_direct_when_down: allow }
          : client,
      ),
    };
    await get().saveSettings(next);
  },
  updateClient: async (id, config) => {
    const current = get().settings;
    if (!current) return;
    const next = {
      ...current,
      clients: current.clients.map((client) =>
        client.id === id ? { ...client, config } : client,
      ),
    };
    await get().saveSettings(next);
  },
  setDefaultRoute: async (route) => {
    const current = get().settings;
    if (!current) return;
    await get().saveSettings({ ...current, default_route: route });
  },
  clearRouteFallbackNotice: () => set({ routeFallbackNotice: null }),
  dismissSettingsApplyNotice: () => set({ settingsApplyNotice: null }),
  applyPendingSettings: async () => {
    if (!get().settingsApplyNotice) return;
    set({ actionPending: true, error: null });
    try {
      await desktop.applyLiveSettings();
      set({ actionPending: false, settingsApplyNotice: null });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
    }
  },
  revertPendingSettings: async () => {
    const notice = get().settingsApplyNotice;
    const current = get().settings;
    if (!notice || !current) return;
    set({ actionPending: true, error: null });
    try {
      const settings = await desktop.saveSettings(
        notice.previous,
        current.revision,
      );
      set({
        settings,
        actionPending: false,
        settingsApplyNotice: null,
      });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
    }
  },
  removeRule: async (input) => {
    const rules = get().rules;
    if (!rules) return;
    set({ actionPending: true, error: null });
    try {
      const next = await desktop.removeRule(input, rules.revision);
      set({ rules: next, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
      throw error;
    }
  },
  refreshRules: async () => {
    set({ actionPending: true, error: null });
    try {
      const rules = await desktop.refreshRules();
      set({ rules, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
    }
  },
  syncCloudRules: async () => {
    if (get().actionPending) {
      return;
    }
    set({ actionPending: true, error: null });
    try {
      const cloudRules = await desktop.syncCloudRules();
      set({ cloudRules, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
    }
  },
  refreshTrafficTotals: async () => {
    if (get().trafficRefreshing) {
      return;
    }
    set({ trafficRefreshing: true });
    try {
      const trafficTotals = await desktop.getTrafficTotals();
      set({ trafficTotals, trafficRefreshing: false });
    } catch {
      set({ trafficRefreshing: false });
    }
  },
  refreshNetworkStatus: async () => {
    if (get().networkRefreshing) {
      return;
    }
    set({ networkRefreshing: true });
    try {
      const networkStatus = await desktop.getNetworkStatus();
      set({ networkStatus, networkRefreshing: false });
    } catch (error) {
      set({
        networkRefreshing: false,
        networkStatus: {
          state: "offline",
          public_ip: null,
          country_code: null,
          city: null,
          checked_at: new Date().toISOString(),
          detail: message(error),
        },
      });
    }
  },
  installDependency: async (id) => {
    set({ installingId: id, error: null, installGuide: null });
    try {
      const result = await desktop.installDependency(id);
      const dependencies = await desktop.listDependencies();
      set({
        dependencies,
        installingId: null,
        installGuide: result.installed ? null : result.guide,
      });
    } catch (error) {
      const guide = await desktop.getInstallGuide(id).catch(() => null);
      set({ installingId: null, error: message(error), installGuide: guide });
    }
  },
  installHelper: async () => {
    set({ installingId: "helper", error: null });
    try {
      await desktop.installHelper();
      const snapshot = await desktop.getSnapshot();
      set({ installingId: null, snapshot });
    } catch (error) {
      set({ installingId: null, error: message(error) });
    }
  },
  runDiagnostics: async () => {
    set({ actionPending: true, diagnostics: null, error: null });
    try {
      const diagnostics = await desktop.diagnostics();
      set({ diagnostics, actionPending: false });
    } catch (error) {
      set({ actionPending: false, error: message(error) });
    }
  },
  applyUpdateProgress: (progress) => {
    const current = get().update;
    if (
      progress.operation_id &&
      current.operation_id &&
      progress.operation_id !== current.operation_id &&
      (current.phase === "downloading" ||
        current.phase === "installing" ||
        current.phase === "restarting")
    ) {
      return;
    }
    set({ update: { ...current, ...progress, error: progress.error ?? null } });
  },
  checkForUpdate: async () => {
    const phase = get().update.phase;
    if (
      phase === "checking" ||
      phase === "downloading" ||
      phase === "installing" ||
      phase === "restarting"
    ) {
      return;
    }
    set({
      update: {
        phase: "checking",
        percent: null,
        version: null,
        error: null,
      },
    });
    try {
      const status = await desktop.checkUpdate();
      set({
        update: updateStatusToProgress(status),
      });
    } catch (error) {
      set({
        update: {
          phase: "failed",
          percent: null,
          version: null,
          error: message(error),
        },
      });
    }
  },
  installUpdate: async () => {
    const phase = get().update.phase;
    if (
      phase === "checking" ||
      phase === "downloading" ||
      phase === "installing" ||
      phase === "restarting"
    ) {
      return;
    }
    const current = get().update;
    set({
      update: {
        phase: "downloading",
        percent: 0,
        version: current.version,
        error: null,
      },
    });
    try {
      await desktop.installUpdate();
    } catch (error) {
      set({
        update: {
          phase: "failed",
          percent: null,
          version: current.version,
          error: message(error),
        },
      });
    }
  },
  retryUpdate: async () => {
    const { update, checkForUpdate, installUpdate } = get();
    if (update.version) {
      set({
        update: {
          phase: "available",
          percent: null,
          version: update.version,
          error: null,
        },
      });
      await installUpdate();
      return;
    }
    await checkForUpdate();
    if (get().update.phase === "available") {
      await installUpdate();
    }
  },
  openRepository: async () => {
    await desktop.openUrl("https://github.com/devlifeX/BiFlow");
  },
  clearError: () => set({ error: null, routeFallbackNotice: null }),
  clearInstallGuide: () => set({ installGuide: null, error: null }),
  retrySideTunnelConnect: async () => {
    const snapshot = get().snapshot;
    const settings = get().settings;
    if (!snapshot || !settings || get().actionPending) {
      return;
    }
    const lastTimeout =
      get().sideTunnelLastTimeout ?? INITIAL_SIDE_TUNNEL_CONNECT_TIMEOUT;
    const nextTimeout = nextSideTunnelRetryTimeout(lastTimeout);
    if (!nextTimeout) {
      return;
    }
    if (failedSideTunnelClients(snapshot, settings.clients).length === 0) {
      return;
    }
    set({
      actionPending: true,
      error: null,
      sideTunnelLastTimeout: nextTimeout,
    });
    try {
      await desktop.retrySideTunnels(nextTimeout);
    } catch (error) {
      set({ error: message(error) });
    } finally {
      set({ actionPending: false });
    }
  },
  connectClient: async (id) => {
    if (get().actionPending) return;
    set({ actionPending: true, clientActionError: null });
    try {
      await desktop.connectClient(id, 60);
    } catch (error) {
      set({ clientActionError: { id, message: message(error) } });
    } finally {
      set({ actionPending: false });
    }
  },
  disconnectClient: async (id) => {
    if (get().actionPending) return;
    set({ actionPending: true, clientActionError: null });
    try {
      await desktop.disconnectClient(id);
    } catch (error) {
      set({ clientActionError: { id, message: message(error) } });
    } finally {
      set({ actionPending: false });
    }
  },
}));

function updateStatusToProgress(status: UpdateStatus): UpdateProgress {
  if (!status.available) {
    return {
      phase: "current",
      percent: null,
      version: null,
      error: null,
      app_available: false,
      rules_available: false,
      thirdparty_available: false,
    };
  }
  return {
    phase: "available",
    percent: null,
    version: status.version,
    error: null,
    app_available: status.app_available,
    rules_available: status.rules_available,
    thirdparty_available: status.thirdparty_available,
  };
}
