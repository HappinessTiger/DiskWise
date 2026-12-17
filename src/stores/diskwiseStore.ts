import { computed, ref } from "vue";
import { defineStore } from "pinia";
import { api } from "@/api/tauri";
import type {
  AiDiagnoseTarget,
  AiProviderConfig,
  AuditLogMeta,
  CleanupAuditReport,
  CleanupProgressEvent,
  DeleteMode,
  DiagnosticReport,
  DirInsight,
  DriveInfo,
  EvaluatedRule,
  PersonalFolderStatus,
  RuntimeInfo,
  SafetyTier,
  ScanProgressEvent,
  ScanSummary,
} from "@/types/diskwise";

export type NavTab =
  | "dashboard"
  | "cleanup"
  | "insights"
  | "radar"
  | "history"
  | "toolbox";
export type ToolboxSubTab = "system" | "dev" | "appdata" | "personal" | "partition";

export const useDiskWiseStore = defineStore("diskwise", () => {
  const drives = ref<DriveInfo[]>([]);
  const selectedRoot = ref<string>("C:\\");
  const runtimeInfo = ref<RuntimeInfo>({
    isElevated: false,
    auditLogDir: "",
    version: "0.1.0",
  });

  const activeTab = ref<NavTab>("dashboard");
  const cleanupTierFilter = ref<SafetyTier | "all">("all");
  const toolboxSubTab = ref<ToolboxSubTab>("system");
  const insightsPendingDrillPath = ref<string | null>(null);

  // Scan state
  const isScanning = ref(false);
  const scanProgress = ref<ScanProgressEvent | null>(null);
  const scanSummary = ref<ScanSummary | null>(null);
  const diagnostics = ref<DiagnosticReport | null>(null);
  const dirInsights = ref<DirInsight[]>([]);
  const personalFolderAlerts = ref<PersonalFolderStatus[]>([]);
  const scanError = ref<string | null>(null);

  // Cleanup selection & execution state
  const selectedRuleIds = ref<string[]>([]);
  const deleteMode = ref<DeleteMode>("permanent");
  const isCleaning = ref(false);
  const isRefreshingPreflight = ref(false);
  const cleanupProgress = ref<CleanupProgressEvent | null>(null);
  const showConfirmModal = ref(false);
  const lastCleanupReport = ref<CleanupAuditReport | null>(null);
  const showResultModal = ref(false);
  const toastState = ref<{ kind: "info" | "ok" | "err"; text: string } | null>(
    null
  );

  // Audit history
  const auditLogs = ref<AuditLogMeta[]>([]);
  const selectedAuditDetail = ref<CleanupAuditReport | null>(null);

  // AI Smart Diagnose (BYOK)
  const aiConfig = ref<AiProviderConfig>({
    presetId: "deepseek",
    baseUrl: "https://api.deepseek.com/v1",
    apiKey: "",
    model: "deepseek-chat",
  });
  const showAiConfigModal = ref(false);
  const showAiDiagnoseModal = ref(false);
  const aiDiagnoseTarget = ref<AiDiagnoseTarget | null>(null);
  const aiConfigVersion = ref(0);

  const aiConfigReady = computed<boolean>(() => {
    const base = aiConfig.value.baseUrl.trim();
    const model = aiConfig.value.model.trim();
    if (!base || !model) return false;
    const isLocal = base.includes("localhost") || base.includes("127.0.0.1");
    return isLocal || aiConfig.value.apiKey.trim().length > 0;
  });

  function openAiDiagnose(target: AiDiagnoseTarget) {
    aiDiagnoseTarget.value = target;
    showAiDiagnoseModal.value = true;
  }

  function closeAiDiagnose() {
    showAiDiagnoseModal.value = false;
  }

  function openAiConfig() {
    showAiConfigModal.value = true;
  }

  async function saveAiProviderConfig(cfg: AiProviderConfig) {
    const saved = await api.saveAiConfig(cfg);
    aiConfig.value = saved;
    aiConfigVersion.value += 1;
    return saved;
  }

  // Theme
  const darkMode = ref<boolean>(
    localStorage.getItem("diskwise.theme") === "dark"
  );

  function applyTheme() {
    document.documentElement.classList.toggle("dark", darkMode.value);
    localStorage.setItem("diskwise.theme", darkMode.value ? "dark" : "light");
  }

  function toggleTheme() {
    darkMode.value = !darkMode.value;
    applyTheme();
  }

  function showToast(
    text: string,
    kind: "info" | "ok" | "err" = "err",
    durationMs = 4500
  ) {
    toastState.value = { kind, text };
    setTimeout(() => {
      if (toastState.value?.text === text) toastState.value = null;
    }, durationMs);
  }

  const currentDrive = computed<DriveInfo | undefined>(() =>
    drives.value.find(
      (d) => d.rootPath.toLowerCase() === selectedRoot.value.toLowerCase()
    )
  );

  const selectedRules = computed<EvaluatedRule[]>(() => {
    if (!diagnostics.value) return [];
    const idSet = new Set(selectedRuleIds.value);
    return diagnostics.value.rules.filter(
      (r) =>
        idSet.has(r.id) &&
        !r.preflightLocked &&
        (r.tier === "safe" || r.tier === "rebuildable")
    );
  });

  const selectedTotalBytes = computed<number>(() =>
    selectedRules.value.reduce((acc, r) => acc + r.totalPhysicalBytes, 0)
  );

  const selectedRebuildableCount = computed<number>(
    () => selectedRules.value.filter((r) => r.tier === "rebuildable").length
  );

  function syncDefaultSelections(report: DiagnosticReport) {
    selectedRuleIds.value = report.rules
      .filter((r) => r.defaultChecked && !r.preflightLocked)
      .map((r) => r.id);
  }

  function toggleRuleSelection(rule: EvaluatedRule) {
    if (
      rule.preflightLocked ||
      (rule.tier !== "safe" && rule.tier !== "rebuildable")
    ) {
      return;
    }
    const idx = selectedRuleIds.value.indexOf(rule.id);
    if (idx >= 0) {
      selectedRuleIds.value.splice(idx, 1);
    } else {
      selectedRuleIds.value.push(rule.id);
    }
  }

  function selectAllSafe() {
    if (!diagnostics.value) return;
    selectedRuleIds.value = diagnostics.value.rules
      .filter((r) => r.tier === "safe" && !r.preflightLocked)
      .map((r) => r.id);
  }

  function clearSelection() {
    selectedRuleIds.value = [];
  }

  function navigateToCleanup(tier: SafetyTier | "all" = "all") {
    cleanupTierFilter.value = tier;
    activeTab.value = "cleanup";
  }

  function navigateToToolbox(sub: ToolboxSubTab = "system") {
    toolboxSubTab.value = sub;
    activeTab.value = "toolbox";
  }

  function navigateToInsights(drillPath?: string) {
    insightsPendingDrillPath.value = drillPath ?? null;
    activeTab.value = "insights";
  }

  let unlistenScan: (() => void) | null = null;
  let unlistenCleanup: (() => void) | null = null;

  async function init() {
    applyTheme();
    try {
      const [driveList, info, logs, savedAi] = await Promise.all([
        api.getDrives(),
        api.getRuntimeInfo(),
        api.getAuditLogs(),
        api.getAiConfig(),
      ]);
      drives.value = driveList;
      runtimeInfo.value = info;
      auditLogs.value = logs;
      aiConfig.value = savedAi;
      if (driveList.length > 0) {
        const sys = driveList.find((d) => d.isSystemDrive) ?? driveList[0];
        selectedRoot.value = sys.rootPath;
      }
    } catch (e) {
      console.error("Failed to initialize DiskWise:", e);
    }

    if (!unlistenScan) {
      unlistenScan = await api.onScanProgress((evt) => {
        scanProgress.value = evt;
      });
    }
    if (!unlistenCleanup) {
      unlistenCleanup = await api.onCleanupProgress((evt) => {
        cleanupProgress.value = evt;
      });
    }
  }

  async function startScan() {
    if (isScanning.value) return;
    isScanning.value = true;
    scanError.value = null;
    scanProgress.value = null;

    try {
      const bundle = await api.startScan(selectedRoot.value);
      scanSummary.value = bundle.scan;
      diagnostics.value = bundle.diagnostics;
      dirInsights.value = bundle.dirInsights;
      personalFolderAlerts.value = bundle.personalFolderAlerts;
      syncDefaultSelections(bundle.diagnostics);
      drives.value = await api.getDrives();
    } catch (e) {
      const msg = String(e);
      if (!msg.toLowerCase().includes("cancel")) {
        scanError.value = msg;
      }
    } finally {
      isScanning.value = false;
      scanProgress.value = null;
    }
  }

  async function cancelScan() {
    if (!isScanning.value) return;
    try {
      await api.cancelScan();
    } catch (e) {
      console.error(e);
    }
  }

  async function refreshPreflight() {
    if (isRefreshingPreflight.value) return;
    isRefreshingPreflight.value = true;
    try {
      const fresh = await api.refreshDiagnostics(selectedRoot.value);
      diagnostics.value = fresh;
      // Preserve user's checked items that are still valid & unlocked
      const validIds = new Set(
        fresh.rules
          .filter(
            (r) =>
              !r.preflightLocked &&
              (r.tier === "safe" || r.tier === "rebuildable")
          )
          .map((r) => r.id)
      );
      selectedRuleIds.value = selectedRuleIds.value.filter((id) =>
        validIds.has(id)
      );
    } catch (e) {
      showToast(String(e));
    } finally {
      isRefreshingPreflight.value = false;
    }
  }

  async function executeSelectedCleanup() {
    const ids = selectedRules.value.map((r) => r.id);
    if (ids.length === 0 || isCleaning.value) return;

    showConfirmModal.value = false;
    isCleaning.value = true;
    cleanupProgress.value = null;

    try {
      const res = await api.runCleanup(ids, deleteMode.value);
      lastCleanupReport.value = res.audit;
      if (res.diagnostics) {
        diagnostics.value = res.diagnostics;
        syncDefaultSelections(res.diagnostics);
      }
      if (res.drives.length > 0) {
        drives.value = res.drives;
      }
      auditLogs.value = await api.getAuditLogs();
      showResultModal.value = true;
    } catch (e) {
      showToast(String(e));
    } finally {
      isCleaning.value = false;
      cleanupProgress.value = null;
    }
  }

  async function loadAuditHistory() {
    try {
      auditLogs.value = await api.getAuditLogs();
    } catch (e) {
      console.error(e);
    }
  }

  async function selectAuditLog(reportId: string) {
    try {
      selectedAuditDetail.value = await api.getAuditLogDetail(reportId);
    } catch (e) {
      showToast(String(e));
    }
  }

  async function openPath(path: string) {
    try {
      await api.openInExplorer(path);
    } catch (e) {
      showToast(String(e));
    }
  }

  async function launchCleanmgr(noticeText?: string) {
    showToast(
      noticeText ||
        "正在以管理员权限拉起 Windows 磁盘清理，大文件首次计算通常需 15~45 秒，请留意弹出的 UAC 与任务栏。",
      "info",
      6000
    );
    try {
      const letter = currentDrive.value?.letter ?? "C";
      await api.launchCleanmgr(letter);
    } catch (e) {
      showToast(String(e), "err");
    }
  }

  async function openStorageSettings() {
    try {
      await api.openWindowsStorageSettings();
    } catch (e) {
      showToast(String(e), "err");
    }
  }

  async function openAppsSettings() {
    try {
      await api.openWindowsAppsSettings();
    } catch (e) {
      showToast(String(e), "err");
    }
  }

  async function relaunchAsAdmin() {
    try {
      await api.relaunchAsAdmin();
    } catch (e) {
      showToast(String(e), "err");
    }
  }

  async function launchFailedUpgradeCleanup(noticeText?: string) {
    try {
      const targets = await api.launchFailedUpgradeCleanup();
      showToast(
        noticeText ||
          `已在管理员终端启动深度清理（${targets.join(", ")}），请在弹出的终端窗口查看进度，完成后回来重新扫描即可。`,
        "ok",
        7000
      );
    } catch (e) {
      showToast(String(e), "err");
    }
  }

  return {
    drives,
    selectedRoot,
    currentDrive,
    runtimeInfo,
    activeTab,
    cleanupTierFilter,
    toolboxSubTab,
    insightsPendingDrillPath,
    isScanning,
    scanProgress,
    scanSummary,
    diagnostics,
    dirInsights,
    personalFolderAlerts,
    scanError,
    selectedRuleIds,
    selectedRules,
    selectedTotalBytes,
    selectedRebuildableCount,
    deleteMode,
    isCleaning,
    isRefreshingPreflight,
    cleanupProgress,
    showConfirmModal,
    lastCleanupReport,
    showResultModal,
    toastState,
    auditLogs,
    selectedAuditDetail,
    aiConfig,
    aiConfigReady,
    aiConfigVersion,
    showAiConfigModal,
    showAiDiagnoseModal,
    aiDiagnoseTarget,
    darkMode,
    init,
    toggleTheme,
    openAiDiagnose,
    closeAiDiagnose,
    openAiConfig,
    saveAiProviderConfig,
    startScan,
    cancelScan,
    refreshPreflight,
    toggleRuleSelection,
    selectAllSafe,
    clearSelection,
    navigateToCleanup,
    navigateToToolbox,
    navigateToInsights,
    executeSelectedCleanup,
    loadAuditHistory,
    selectAuditLog,
    openPath,
    launchCleanmgr,
    openStorageSettings,
    openAppsSettings,
    relaunchAsAdmin,
    launchFailedUpgradeCleanup,
    showToast,
  };
});
