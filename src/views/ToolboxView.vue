<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import {
  AlertTriangle,
  ArrowRightLeft,
  CheckCircle2,
  Cpu,
  ExternalLink,
  FolderOpen,
  FolderSync,
  HardDrive,
  HardDriveDownload,
  Link2,
  Loader2,
  Lock,
  Maximize2,
  Pause,
  Play,
  RefreshCw,
  RotateCcw,
  Search,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Terminal,
  Trash2,
  X,
} from "@lucide/vue";
import { api } from "@/api/tauri";
import { type ToolboxSubTab, useDiskWiseStore } from "@/stores/diskwiseStore";
import type {
  AppDataFolderCandidate,
  AppDataScanOverview,
  DevMigrationOverview,
  DiskPartitionOverview,
  HibernateMode,
  InterruptedMigrationItem,
  MigrationProgressEvent,
  PartitionSegment,
  PersonalFolderStatus,
  PhysicalDiskLayout,
  SystemActionResult,
  SystemToolboxStatus,
} from "@/types/diskwise";
import { formatBytes, formatCount, formatIsoDateTime } from "@/utils/format";

const store = useDiskWiseStore();
const { t, locale } = useI18n();

const subTab = ref<ToolboxSubTab>(store.toolboxSubTab);
const feedbackBanner = ref<{ kind: "ok" | "err"; text: string } | null>(null);

// Tab 1: System slimming
const systemStatus = ref<SystemToolboxStatus | null>(null);
const loadingSystem = ref(false);
const runningSystemAction = ref<string | null>(null);
const lastSystemResult = ref<SystemActionResult | null>(null);
const selectedPagefileDrive = ref<string>("D:");

// Tab 2: Developer native migration
const devOverview = ref<DevMigrationOverview | null>(null);
const loadingDev = ref(false);
const jbTargetBase = ref<string>("D:\\DiskWise\\JetBrains");
const envInputs = ref<Record<string, string>>({});
const busyDevId = ref<string | null>(null);

// Tab 3: AppData Junction mover
const appDataOverview = ref<AppDataScanOverview | null>(null);
const scanningAppData = ref(false);
const appDataTargetRoot = ref<string>("D:\\DiskWise\\AppDataMoved");
const appDataSearchQuery = ref<string>("");
const appDataMinMb = ref<number>(100);
const appDataThresholds = [100, 10, 0];
const checkingLockPath = ref<string | null>(null);
const recoveringPath = ref<string | null>(null);
const isMigrating = ref(false);
const isCancellingMigration = ref(false);
const migrationProgress = ref<MigrationProgressEvent | null>(null);
const migrationPaused = ref(false);

const filteredAppDataCandidates = computed(() => {
  const list = appDataOverview.value?.candidates ?? [];
  const q = appDataSearchQuery.value.trim().toLowerCase();
  if (!q) return list;
  return list.filter((cand) => {
    const procNames = cand.lockingProcesses
      .map((p) => `${p.appName} ${p.serviceName}`)
      .join(" ");
    const hay = `${cand.name} ${cand.scope} ${cand.path} ${cand.junctionTarget ?? ""} ${procNames}`.toLowerCase();
    return hay.includes(q);
  });
});

// Tab 4: Foolproof Personal Shell Folders
const personalFolders = ref<PersonalFolderStatus[]>([]);
const loadingPersonal = ref(false);
const personalTargetInputs = ref<Record<string, string>>({});
const pendingPersonalConfirm = ref<{
  folder: PersonalFolderStatus;
  target: string;
} | null>(null);

// Tab 5: C: Partition Expansion Advisor & Safe Native Expander
const partitionOverview = ref<DiskPartitionOverview | null>(null);
const loadingPartition = ref(false);
const extendingPartition = ref(false);

let unlistenMigration: (() => void) | null = null;

function notify(kind: "ok" | "err", text: string) {
  feedbackBanner.value = { kind, text };
}

async function loadSystemStatus() {
  loadingSystem.value = true;
  try {
    const status = await api.getSystemToolboxStatus();
    systemStatus.value = status;
    const candidates = status.pagefile?.candidateDrives ?? [];
    if (candidates.length > 0 && !candidates.includes(selectedPagefileDrive.value)) {
      selectedPagefileDrive.value = candidates[0];
    }
  } catch (e) {
    notify("err", String(e));
  } finally {
    loadingSystem.value = false;
  }
}

async function runRelocatePagefile() {
  if (!selectedPagefileDrive.value || runningSystemAction.value !== null) return;
  runningSystemAction.value = "pagefile_move";
  feedbackBanner.value = null;
  try {
    const res = await api.relocatePagefile(selectedPagefileDrive.value);
    lastSystemResult.value = res;
    await loadSystemStatus();
    notify("ok", res.output || `Pagefile -> ${selectedPagefileDrive.value}`);
  } catch (e) {
    notify("err", String(e));
  } finally {
    runningSystemAction.value = null;
  }
}

async function runResetPagefileAuto() {
  if (runningSystemAction.value !== null) return;
  runningSystemAction.value = "pagefile_reset";
  feedbackBanner.value = null;
  try {
    const res = await api.resetPagefileAuto();
    lastSystemResult.value = res;
    await loadSystemStatus();
    notify("ok", res.output || "Pagefile restored to Windows automatic management.");
  } catch (e) {
    notify("err", String(e));
  } finally {
    runningSystemAction.value = null;
  }
}

async function runHibernate(mode: HibernateMode) {
  runningSystemAction.value = `hiber_${mode}`;
  feedbackBanner.value = null;
  try {
    const res = await api.setHibernationMode(mode);
    lastSystemResult.value = res;
    await loadSystemStatus();
    store.drives = await api.getDrives();
    notify(res.success ? "ok" : "err", res.success ? `powercfg /h (${mode}) OK` : res.output);
  } catch (e) {
    notify("err", String(e));
  } finally {
    runningSystemAction.value = null;
  }
}

async function runResetWuCache() {
  runningSystemAction.value = "wu_reset";
  feedbackBanner.value = null;
  try {
    const res = await api.resetWuCache();
    lastSystemResult.value = res;
    await loadSystemStatus();
    store.drives = await api.getDrives();
    notify(res.success ? "ok" : "err", res.success ? "Windows Update cache reset completed" : res.output);
  } catch (e) {
    notify("err", String(e));
  } finally {
    runningSystemAction.value = null;
  }
}

async function runQueryVss() {
  runningSystemAction.value = "vss";
  feedbackBanner.value = null;
  try {
    const res = await api.queryVssStorage();
    lastSystemResult.value = res;
  } catch (e) {
    notify("err", String(e));
  } finally {
    runningSystemAction.value = null;
  }
}

async function runDism() {
  try {
    await api.launchDismCleanup();
  } catch (e) {
    notify("err", String(e));
  }
}

async function loadDevOverview() {
  loadingDev.value = true;
  try {
    const data = await api.getDevMigrationOverview();
    devOverview.value = data;
    if (data.suggestedBaseDir) {
      jbTargetBase.value = `${data.suggestedBaseDir}\\JetBrains`;
    }
    const nextInputs: Record<string, string> = {};
    for (const item of data.envTargets) {
      nextInputs[item.id] = item.currentConfigured || item.suggestedTarget;
    }
    envInputs.value = nextInputs;
  } catch (e) {
    notify("err", String(e));
  } finally {
    loadingDev.value = false;
  }
}

async function applyJbStage1(folderName: string) {
  busyDevId.value = folderName;
  feedbackBanner.value = null;
  try {
    await api.configureJetBrainsMigration(folderName, jbTargetBase.value);
    await loadDevOverview();
    notify("ok", `${folderName}: idea.properties updated (UTF-8 without BOM). Restart IDE once to verify.`);
  } catch (e) {
    notify("err", String(e));
  } finally {
    busyDevId.value = null;
  }
}

async function runJbStage2Clean(folderName: string) {
  busyDevId.value = folderName;
  feedbackBanner.value = null;
  try {
    const freed = await api.cleanJetBrainsOldCache(folderName);
    await loadDevOverview();
    store.drives = await api.getDrives();
    notify("ok", `${folderName}: reclaimed ${formatBytes(freed)} from old C: cache!`);
  } catch (e) {
    notify("err", String(e));
  } finally {
    busyDevId.value = null;
  }
}

async function applyEnvRelocation(toolId: string) {
  const dest = envInputs.value[toolId];
  if (!dest) return;
  busyDevId.value = toolId;
  feedbackBanner.value = null;
  try {
    await api.applyDevEnvMigration(toolId, dest);
    await loadDevOverview();
    notify("ok", `${toolId} -> ${dest}`);
  } catch (e) {
    notify("err", String(e));
  } finally {
    busyDevId.value = null;
  }
}

async function scanAppData() {
  scanningAppData.value = true;
  feedbackBanner.value = null;
  try {
    const res = await api.scanAppDataJunctionCandidates(
      appDataMinMb.value * 1024 * 1024
    );
    appDataOverview.value = res;
    if (res.suggestedTargetRoot) {
      appDataTargetRoot.value = res.suggestedTargetRoot;
    }
  } catch (e) {
    notify("err", String(e));
  } finally {
    scanningAppData.value = false;
  }
}

function setAppDataThreshold(mb: number) {
  if (appDataMinMb.value === mb || scanningAppData.value) return;
  appDataMinMb.value = mb;
  scanAppData();
}

async function checkLocksForAppData(candidate: AppDataFolderCandidate) {
  checkingLockPath.value = candidate.path;
  try {
    const res = await api.preflightAppDataJunction(candidate.path);
    candidate.lockingProcesses = res.lockingProcesses;
  } catch (e) {
    notify("err", String(e));
  } finally {
    checkingLockPath.value = null;
  }
}

async function startJunctionMigrate(candidate: AppDataFolderCandidate) {
  if (isMigrating.value) return;
  feedbackBanner.value = null;
  isMigrating.value = true;
  isCancellingMigration.value = false;
  migrationPaused.value = false;
  migrationProgress.value = {
    operation: "migrate",
    name: candidate.name,
    phase: "preflight",
    copiedBytes: 0,
    totalBytes: candidate.physicalBytes,
    speedBytesPerSec: 0,
    etaSecs: 0,
    paused: false,
  };

  try {
    const record = await api.startAppDataJunctionMigration(
      candidate.path,
      candidate.scope,
      appDataTargetRoot.value
    );
    notify("ok", `${record.name} -> ${record.targetPath} (${formatBytes(record.sizeBytes)})`);
    await scanAppData();
    store.drives = await api.getDrives();
  } catch (e) {
    notify("err", String(e));
  } finally {
    isMigrating.value = false;
    isCancellingMigration.value = false;
    migrationProgress.value = null;
  }
}

async function restoreJunction(recordId: string, name: string, sizeBytes: number) {
  if (isMigrating.value) return;
  feedbackBanner.value = null;
  isMigrating.value = true;
  isCancellingMigration.value = false;
  migrationPaused.value = false;
  migrationProgress.value = {
    operation: "restore",
    name,
    phase: "restoring",
    copiedBytes: 0,
    totalBytes: sizeBytes,
    speedBytesPerSec: 0,
    etaSecs: 0,
    paused: false,
  };

  try {
    await api.restoreAppDataJunction(recordId);
    notify("ok", `${name} restored losslessly to C: drive.`);
    await scanAppData();
    store.drives = await api.getDrives();
  } catch (e) {
    notify("err", String(e));
  } finally {
    isMigrating.value = false;
    isCancellingMigration.value = false;
    migrationProgress.value = null;
  }
}

async function recoverInterruptedItem(item: InterruptedMigrationItem) {
  if (recoveringPath.value) return;
  recoveringPath.value = item.remnantPath;
  feedbackBanner.value = null;
  try {
    const msg = await api.recoverInterruptedJunction(
      item.remnantPath,
      item.originalPath,
      item.kind
    );
    notify("ok", msg);
    await scanAppData();
    store.drives = await api.getDrives();
  } catch (e) {
    notify("err", String(e));
  } finally {
    recoveringPath.value = null;
  }
}

async function togglePauseMigration() {
  migrationPaused.value = !migrationPaused.value;
  await api.setMigrationPaused(migrationPaused.value);
}

async function cancelMigration() {
  if (isCancellingMigration.value) return;
  isCancellingMigration.value = true;
  await api.cancelMigration();
}

async function loadPersonalFolders() {
  loadingPersonal.value = true;
  try {
    const list = await api.getPersonalFoldersStatus();
    personalFolders.value = list;
    const nextInputs: Record<string, string> = {};
    for (const f of list) {
      nextInputs[f.id] =
        personalTargetInputs.value[f.id] ||
        f.suggestedTargetPath ||
        `D:\\UserData\\${f.id.charAt(0).toUpperCase()}${f.id.slice(1)}`;
    }
    personalTargetInputs.value = nextInputs;
  } catch (e) {
    notify("err", String(e));
  } finally {
    loadingPersonal.value = false;
  }
}

function requestPersonalMove(folder: PersonalFolderStatus) {
  const target = (personalTargetInputs.value[folder.id] || "").trim();
  if (!target) return;
  pendingPersonalConfirm.value = { folder, target };
}

async function confirmPersonalMove() {
  const req = pendingPersonalConfirm.value;
  if (!req || isMigrating.value) return;
  pendingPersonalConfirm.value = null;

  feedbackBanner.value = null;
  isMigrating.value = true;
  isCancellingMigration.value = false;
  migrationPaused.value = false;
  migrationProgress.value = {
    operation: "migrate",
    name: locale.value === "en-US" ? req.folder.labelEn : req.folder.labelZh,
    phase: "copying",
    copiedBytes: 0,
    totalBytes: req.folder.physicalBytes,
    speedBytesPerSec: 0,
    etaSecs: 0,
    paused: false,
  };

  try {
    const updated = await api.movePersonalFolder(req.folder.id, req.target);
    notify("ok", `${updated.labelZh} -> ${updated.currentPath}`);
    await loadPersonalFolders();
    store.drives = await api.getDrives();
  } catch (e) {
    notify("err", String(e));
  } finally {
    isMigrating.value = false;
    isCancellingMigration.value = false;
    migrationProgress.value = null;
  }
}

async function restorePersonalFolder(folder: PersonalFolderStatus) {
  if (isMigrating.value) return;
  feedbackBanner.value = null;
  isMigrating.value = true;
  isCancellingMigration.value = false;
  migrationPaused.value = false;
  migrationProgress.value = {
    operation: "restore",
    name: locale.value === "en-US" ? folder.labelEn : folder.labelZh,
    phase: "restoring",
    copiedBytes: 0,
    totalBytes: folder.physicalBytes,
    speedBytesPerSec: 0,
    etaSecs: 0,
    paused: false,
  };

  try {
    const updated = await api.restorePersonalFolder(folder.id);
    notify("ok", `${updated.labelZh} -> ${updated.currentPath}`);
    await loadPersonalFolders();
    store.drives = await api.getDrives();
  } catch (e) {
    notify("err", String(e));
  } finally {
    isMigrating.value = false;
    isCancellingMigration.value = false;
    migrationProgress.value = null;
  }
}

async function loadPartitionLayout() {
  loadingPartition.value = true;
  try {
    partitionOverview.value = await api.getDiskPartitionLayout();
  } catch (e) {
    notify("err", String(e));
  } finally {
    loadingPartition.value = false;
  }
}

async function runExtendSystemPartition() {
  if (extendingPartition.value) return;
  extendingPartition.value = true;
  feedbackBanner.value = null;
  try {
    const res = await api.extendSystemPartitionNative();
    notify(res.success ? "ok" : "err", res.output || "Partition extended.");
    await loadPartitionLayout();
    store.drives = await api.getDrives();
  } catch (e) {
    notify("err", String(e));
  } finally {
    extendingPartition.value = false;
  }
}

async function openDiskMgmt() {
  try {
    await api.openDiskManagement();
  } catch (e) {
    notify("err", String(e));
  }
}

function computeSegmentPercents(disk: PhysicalDiskLayout): number[] {
  const segs = disk.segments;
  if (segs.length === 0) return [];
  const total = Math.max(
    disk.sizeBytes,
    segs.reduce((acc, s) => acc + s.sizeBytes, 0),
    1
  );
  // Give tiny partitions (EFI / Recovery) a readable minimum floor of 3.5%, then normalize to 100%
  const raw = segs.map((s) => Math.max(3.5, (s.sizeBytes / total) * 100));
  const sum = raw.reduce((a, b) => a + b, 0);
  return raw.map((v) => (v / sum) * 100);
}

function segmentBarClass(seg: PartitionSegment): string {
  if (seg.isSystemPartition) {
    return "bg-indigo-600 text-white";
  }
  if (seg.isAdjacentUnallocated) {
    return "bg-emerald-100 text-emerald-800 border-2 border-dashed border-emerald-500 dark:bg-emerald-950/60 dark:text-emerald-200 dark:border-emerald-400";
  }
  if (seg.kind === "unallocated") {
    return "bg-slate-100 text-slate-500 border border-dashed border-slate-400 dark:bg-slate-800/70 dark:text-slate-400 dark:border-slate-600";
  }
  if (seg.kind === "data") {
    return seg.isBlockingSystemExpand
      ? "bg-sky-500 text-white ring-2 ring-inset ring-amber-300"
      : "bg-sky-500 text-white";
  }
  if (seg.isBlockingSystemExpand) {
    return "bg-amber-500 text-white";
  }
  return "bg-slate-300 text-slate-700 dark:bg-slate-700 dark:text-slate-200";
}

function switchSubTab(next: ToolboxSubTab) {
  subTab.value = next;
  store.toolboxSubTab = next;
  feedbackBanner.value = null;
  if (next === "system" && !systemStatus.value) {
    loadSystemStatus();
  } else if (next === "dev" && !devOverview.value) {
    loadDevOverview();
  } else if (next === "appdata" && !appDataOverview.value) {
    scanAppData();
  } else if (next === "personal") {
    loadPersonalFolders();
  } else if (next === "partition" && !partitionOverview.value) {
    loadPartitionLayout();
  }
}

watch(
  () => store.toolboxSubTab,
  (val) => {
    if (val !== subTab.value) {
      switchSubTab(val);
    }
  }
);

function migPercent(): number {
  const p = migrationProgress.value;
  if (!p || p.totalBytes === 0) return 10;
  return Math.min(100, Math.round((p.copiedBytes / p.totalBytes) * 100));
}

onMounted(async () => {
  subTab.value = store.toolboxSubTab;
  if (subTab.value === "personal") {
    await loadPersonalFolders();
  } else if (subTab.value === "dev") {
    await loadDevOverview();
  } else if (subTab.value === "appdata") {
    await scanAppData();
  } else if (subTab.value === "partition") {
    await loadPartitionLayout();
  } else {
    await loadSystemStatus();
  }
  unlistenMigration = await api.onMigrationProgress((evt) => {
    migrationProgress.value = evt;
  });
});

onUnmounted(() => {
  if (unlistenMigration) unlistenMigration();
});
</script>

<template>
  <div class="space-y-5 pb-10">
    <!-- Header -->
    <div>
      <h2 class="text-lg font-bold text-slate-900 dark:text-white">
        {{ t("toolbox.title") }}
      </h2>
      <p class="text-xs text-slate-500 dark:text-slate-400">
        {{ t("toolbox.subtitle") }}
      </p>
    </div>

    <!-- Sub-Navigation Tabs -->
    <div class="flex flex-wrap items-center gap-2 border-b border-slate-200 pb-3 dark:border-slate-800">
      <button
        type="button"
        @click="switchSubTab('system')"
        class="inline-flex items-center gap-1.5 rounded-xl px-3.5 py-2 text-xs font-semibold transition-colors cursor-pointer"
        :class="
          subTab === 'system'
            ? 'bg-slate-900 text-white dark:bg-indigo-600'
            : 'bg-white text-slate-600 border border-slate-200 hover:bg-slate-50 dark:bg-slate-900 dark:text-slate-300 dark:border-slate-800'
        "
      >
        <Shield class="h-3.5 w-3.5" />
        {{ t("toolbox.tabSystem") }}
      </button>

      <button
        type="button"
        @click="switchSubTab('dev')"
        class="inline-flex items-center gap-1.5 rounded-xl px-3.5 py-2 text-xs font-semibold transition-colors cursor-pointer"
        :class="
          subTab === 'dev'
            ? 'bg-slate-900 text-white dark:bg-indigo-600'
            : 'bg-white text-slate-600 border border-slate-200 hover:bg-slate-50 dark:bg-slate-900 dark:text-slate-300 dark:border-slate-800'
        "
      >
        <Cpu class="h-3.5 w-3.5" />
        {{ t("toolbox.tabDev") }}
      </button>

      <button
        type="button"
        @click="switchSubTab('appdata')"
        class="inline-flex items-center gap-1.5 rounded-xl px-3.5 py-2 text-xs font-semibold transition-colors cursor-pointer"
        :class="
          subTab === 'appdata'
            ? 'bg-slate-900 text-white dark:bg-indigo-600'
            : 'bg-white text-slate-600 border border-slate-200 hover:bg-slate-50 dark:bg-slate-900 dark:text-slate-300 dark:border-slate-800'
        "
      >
        <ArrowRightLeft class="h-3.5 w-3.5" />
        {{ t("toolbox.tabAppData") }}
      </button>

      <button
        type="button"
        @click="switchSubTab('personal')"
        class="inline-flex items-center gap-1.5 rounded-xl px-3.5 py-2 text-xs font-semibold transition-colors cursor-pointer"
        :class="
          subTab === 'personal'
            ? 'bg-slate-900 text-white dark:bg-indigo-600'
            : 'bg-white text-slate-600 border border-slate-200 hover:bg-slate-50 dark:bg-slate-900 dark:text-slate-300 dark:border-slate-800'
        "
      >
        <HardDrive class="h-3.5 w-3.5" />
        {{ t("toolbox.tabPersonal") }}
      </button>

      <button
        type="button"
        @click="switchSubTab('partition')"
        class="inline-flex items-center gap-1.5 rounded-xl px-3.5 py-2 text-xs font-semibold transition-colors cursor-pointer"
        :class="
          subTab === 'partition'
            ? 'bg-slate-900 text-white dark:bg-indigo-600'
            : 'bg-white text-slate-600 border border-slate-200 hover:bg-slate-50 dark:bg-slate-900 dark:text-slate-300 dark:border-slate-800'
        "
      >
        <Maximize2 class="h-3.5 w-3.5" />
        {{ t("toolbox.tabPartition") }}
      </button>
    </div>

    <!-- Feedback Banner -->
    <div
      v-if="feedbackBanner"
      class="flex items-start justify-between gap-3 rounded-xl border px-4 py-3 text-xs"
      :class="
        feedbackBanner.kind === 'ok'
          ? 'border-emerald-200 bg-emerald-50 text-emerald-800 dark:border-emerald-900/60 dark:bg-emerald-950/35 dark:text-emerald-200'
          : 'border-rose-200 bg-rose-50 text-rose-800 dark:border-rose-900/60 dark:bg-rose-950/35 dark:text-rose-200'
      "
    >
      <div class="flex items-start gap-2">
        <CheckCircle2 v-if="feedbackBanner.kind === 'ok'" class="h-4 w-4 shrink-0 mt-0.5" />
        <AlertTriangle v-else class="h-4 w-4 shrink-0 mt-0.5" />
        <span class="break-all">{{ feedbackBanner.text }}</span>
      </div>
      <button type="button" @click="feedbackBanner = null" class="cursor-pointer opacity-70 hover:opacity-100">
        <X class="h-3.5 w-3.5" />
      </button>
    </div>

    <!-- ==================== TAB 1: SYSTEM SLIMMING (ON-DEMAND UAC) ==================== -->
    <div v-if="subTab === 'system'" class="space-y-4">
      <div class="flex items-center justify-between gap-3 rounded-xl border border-indigo-200/80 bg-indigo-50/70 px-4 py-3 text-xs text-indigo-800 dark:border-indigo-900/60 dark:bg-indigo-950/30 dark:text-indigo-200">
        <div class="flex items-center gap-2">
          <ShieldCheck class="h-4 w-4 shrink-0" />
          <span>{{ t("toolbox.uacHint") }}</span>
        </div>
        <button
          type="button"
          :disabled="loadingSystem"
          @click="loadSystemStatus()"
          class="inline-flex shrink-0 items-center gap-1 rounded-lg bg-white/80 px-2.5 py-1 text-[11px] font-semibold text-indigo-700 hover:bg-white dark:bg-indigo-900/50 dark:text-indigo-200 cursor-pointer"
        >
          <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': loadingSystem }" />
          {{ t("toolbox.refresh") }}
        </button>
      </div>

      <div class="grid grid-cols-1 lg:grid-cols-2 gap-4">
        <!-- Hibernation card -->
        <div class="rounded-2xl border border-slate-200 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900 space-y-3">
          <div class="flex items-start justify-between gap-2">
            <div>
              <h3 class="text-sm font-semibold text-slate-900 dark:text-white">
                {{ t("toolbox.hiberTitle") }}
              </h3>
              <p class="mt-1 text-xs text-slate-500 dark:text-slate-400">
                {{ t("toolbox.hiberDesc") }}
              </p>
            </div>
            <span
              class="shrink-0 rounded-full px-2.5 py-1 text-xs font-bold tabular-nums"
              :class="
                systemStatus?.hiberfilExists
                  ? 'bg-amber-50 text-amber-700 dark:bg-amber-500/15 dark:text-amber-300'
                  : 'bg-emerald-50 text-emerald-700 dark:bg-emerald-500/15 dark:text-emerald-300'
              "
            >
              {{
                systemStatus?.hiberfilExists
                  ? t("toolbox.hiberActive", { size: formatBytes(systemStatus.hiberfilBytes) })
                  : t("toolbox.hiberDisabled")
              }}
            </span>
          </div>

          <div class="flex flex-wrap gap-2 pt-1">
            <button
              type="button"
              :disabled="runningSystemAction !== null"
              @click="runHibernate('off')"
              class="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 disabled:opacity-50 cursor-pointer"
            >
              <Loader2 v-if="runningSystemAction === 'hiber_off'" class="h-3.5 w-3.5 animate-spin" />
              {{ t("toolbox.hiberOff") }}
            </button>
            <button
              type="button"
              :disabled="runningSystemAction !== null"
              @click="runHibernate('reduced')"
              class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
            >
              {{ t("toolbox.hiberReduced") }}
            </button>
            <button
              type="button"
              :disabled="runningSystemAction !== null"
              @click="runHibernate('full')"
              class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
            >
              {{ t("toolbox.hiberFull") }}
            </button>
          </div>
        </div>

        <!-- Virtual Memory (pagefile.sys) card -->
        <div class="rounded-2xl border border-slate-200 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900 space-y-3">
          <div class="flex items-start justify-between gap-2">
            <div>
              <h3 class="text-sm font-semibold text-slate-900 dark:text-white">
                {{ t("toolbox.pagefileTitle") }}
              </h3>
              <p class="mt-1 text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
                {{ t("toolbox.pagefileDesc") }}
              </p>
            </div>
            <span
              class="shrink-0 rounded-full px-2.5 py-1 text-xs font-bold tabular-nums"
              :class="
                (systemStatus?.pagefile?.systemDriveBytes ?? 0) > 0
                  ? 'bg-amber-50 text-amber-700 dark:bg-amber-500/15 dark:text-amber-300'
                  : 'bg-emerald-50 text-emerald-700 dark:bg-emerald-500/15 dark:text-emerald-300'
              "
            >
              {{
                t("toolbox.pagefileCurrentC", {
                  size: formatBytes(systemStatus?.pagefile?.systemDriveBytes ?? 0),
                })
              }}
            </span>
          </div>

          <div class="rounded-lg bg-slate-50 px-3 py-2 text-[11px] font-medium text-slate-600 dark:bg-slate-950/60 dark:text-slate-300">
            <span v-if="systemStatus?.pagefile?.automaticManaged">
              {{ t("toolbox.pagefileAutoMode") }}
            </span>
            <span v-else>
              {{
                t("toolbox.pagefileCustomMode", {
                  entries:
                    (systemStatus?.pagefile?.entries ?? [])
                      .map((e) =>
                        e.systemManaged
                          ? `${e.path} (Auto)`
                          : `${e.path} (${e.initialMb}~${e.maxMb} MB)`
                      )
                      .join(", ") || "Custom",
                })
              }}
            </span>
          </div>

          <div
            v-if="(systemStatus?.pagefile?.candidateDrives?.length ?? 0) > 0"
            class="flex flex-wrap items-center gap-2 pt-0.5"
          >
            <span class="text-[11px] text-slate-500 dark:text-slate-400">
              {{ t("toolbox.pagefileTargetLabel") }}
            </span>
            <select
              v-model="selectedPagefileDrive"
              class="rounded-lg border border-slate-200 bg-slate-50 px-2.5 py-1.5 text-xs font-mono font-semibold text-slate-800 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-100"
            >
              <option
                v-for="drv in systemStatus!.pagefile.candidateDrives"
                :key="drv"
                :value="drv"
              >
                {{ drv }}
              </option>
            </select>
            <button
              type="button"
              :disabled="runningSystemAction !== null"
              @click="runRelocatePagefile()"
              class="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-indigo-700 disabled:opacity-50 cursor-pointer"
            >
              <Loader2 v-if="runningSystemAction === 'pagefile_move'" class="h-3.5 w-3.5 animate-spin" />
              <ArrowRightLeft v-else class="h-3.5 w-3.5" />
              {{ t("toolbox.pagefileRelocateBtn") }}
            </button>
            <button
              v-if="!systemStatus?.pagefile?.automaticManaged"
              type="button"
              :disabled="runningSystemAction !== null"
              @click="runResetPagefileAuto()"
              class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
            >
              <Loader2 v-if="runningSystemAction === 'pagefile_reset'" class="h-3.5 w-3.5 animate-spin" />
              <RotateCcw v-else class="h-3.5 w-3.5" />
              {{ t("toolbox.pagefileResetBtn") }}
            </button>
          </div>
          <div v-else class="text-[11px] text-slate-400">
            {{ t("toolbox.pagefileNoDrive") }}
          </div>
        </div>

        <!-- Windows Update safe reset -->
        <div class="rounded-2xl border border-slate-200 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900 space-y-3">
          <div class="flex items-start justify-between gap-2">
            <div>
              <h3 class="text-sm font-semibold text-slate-900 dark:text-white">
                {{ t("toolbox.wuTitle") }}
              </h3>
              <p class="mt-1 text-xs text-slate-500 dark:text-slate-400">
                {{ t("toolbox.wuDesc") }}
              </p>
            </div>
            <span class="shrink-0 rounded-full bg-slate-100 px-2.5 py-1 text-xs font-bold tabular-nums text-slate-700 dark:bg-slate-800 dark:text-slate-200">
              {{ formatBytes(systemStatus?.windowsUpdateCacheBytes ?? 0) }}
            </span>
          </div>

          <div
            v-if="systemStatus?.rebootPending"
            class="flex items-center gap-1.5 rounded-lg bg-rose-50 px-3 py-2 text-xs text-rose-700 dark:bg-rose-950/40 dark:text-rose-300"
          >
            <Lock class="h-3.5 w-3.5 shrink-0" />
            <span>{{ t("toolbox.wuPendingWarn") }}</span>
          </div>

          <button
            type="button"
            :disabled="runningSystemAction !== null || systemStatus?.rebootPending"
            @click="runResetWuCache()"
            class="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-indigo-700 disabled:opacity-45 cursor-pointer"
          >
            <Loader2 v-if="runningSystemAction === 'wu_reset'" class="h-3.5 w-3.5 animate-spin" />
            {{ t("toolbox.wuResetBtn") }}
          </button>
        </div>

        <!-- DISM WinSxS Cleanup -->
        <div class="rounded-2xl border border-slate-200 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900 space-y-3">
          <div>
            <h3 class="text-sm font-semibold text-slate-900 dark:text-white">
              {{ t("toolbox.dismTitle") }}
            </h3>
            <p class="mt-1 text-xs text-slate-500 dark:text-slate-400">
              {{ t("toolbox.dismDesc") }}
            </p>
          </div>
          <button
            type="button"
            @click="runDism()"
            class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-slate-900 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-slate-800 dark:border-slate-700 dark:bg-indigo-600 dark:hover:bg-indigo-500 cursor-pointer"
          >
            <Terminal class="h-3.5 w-3.5" />
            {{ t("toolbox.dismBtn") }}
          </button>
        </div>

        <!-- VSS Shadow Storage Query & Upgrade Remnants Cleanup -->
        <div class="rounded-2xl border border-slate-200 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900 space-y-3">
          <div class="flex items-start justify-between gap-2">
            <div>
              <h3 class="text-sm font-semibold text-slate-900 dark:text-white">
                {{ t("toolbox.cleanmgrTitle") }} & VSS
              </h3>
              <p class="mt-1 text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
                {{ t("toolbox.cleanmgrDesc") }}
              </p>
              <p
                v-if="(systemStatus?.upgradeRemnantsBytes ?? 0) > 0"
                class="mt-1.5 text-xs font-semibold text-orange-600 dark:text-orange-400"
              >
                {{ t("toolbox.cleanmgrRemnants", { size: formatBytes(systemStatus!.upgradeRemnantsBytes) }) }}
              </p>
            </div>
          </div>

          <div class="flex flex-wrap gap-2">
            <button
              v-if="(systemStatus?.failedBtWsPaths?.length ?? 0) > 0 && !systemStatus?.rebootPending"
              type="button"
              @click="store.launchFailedUpgradeCleanup(t('actions.deepUpgradeToast'))"
              class="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 cursor-pointer"
            >
              <ShieldCheck class="h-3.5 w-3.5" />
              {{ t("actions.deepCleanUpgrade") }}
            </button>
            <button
              type="button"
              @click="store.launchCleanmgr(t('actions.cleanmgrToast'))"
              class="inline-flex items-center gap-1.5 rounded-lg bg-orange-600 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-orange-700 cursor-pointer"
            >
              <HardDriveDownload class="h-3.5 w-3.5" />
              {{ t("actions.openCleanmgr") }}
            </button>
            <button
              type="button"
              @click="store.openStorageSettings()"
              class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
            >
              <ExternalLink class="h-3.5 w-3.5" />
              {{ t("actions.openStorageSettings") }}
            </button>
            <button
              type="button"
              :disabled="runningSystemAction !== null"
              @click="runQueryVss()"
              class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
            >
              <Loader2 v-if="runningSystemAction === 'vss'" class="h-3.5 w-3.5 animate-spin" />
              <Search v-else class="h-3.5 w-3.5" />
              {{ t("toolbox.vssBtn") }}
            </button>
          </div>
        </div>
      </div>

      <!-- Command output box -->
      <div
        v-if="lastSystemResult"
        class="rounded-2xl border border-slate-200 bg-slate-950 p-4 text-slate-100 dark:border-slate-800"
      >
        <div class="flex items-center justify-between text-xs text-slate-400 mb-2">
          <span class="font-semibold text-slate-200">{{ t("toolbox.outputTitle") }} ({{ lastSystemResult.action }})</span>
          <span v-if="lastSystemResult.afterFreeBytes !== lastSystemResult.beforeFreeBytes" class="text-emerald-400 font-semibold tabular-nums">
            {{ formatBytes(lastSystemResult.beforeFreeBytes) }} → {{ formatBytes(lastSystemResult.afterFreeBytes) }}
          </span>
        </div>
        <pre class="max-h-56 overflow-auto whitespace-pre-wrap font-mono text-[11px] leading-relaxed text-slate-300">{{ lastSystemResult.output || "(Exit code " + lastSystemResult.exitCode + ")" }}</pre>
      </div>
    </div>

    <!-- ==================== TAB 2: DEVELOPER NATIVE MIGRATION ==================== -->
    <div v-else-if="subTab === 'dev'" class="space-y-6">
      <!-- JetBrains Two-Stage Safe Migrator -->
      <div class="rounded-2xl border border-slate-200 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900 space-y-4">
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div class="max-w-2xl">
            <h3 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
              <FolderSync class="h-4 w-4 text-indigo-600 dark:text-indigo-400" />
              {{ t("toolbox.jbTitle") }}
            </h3>
            <p class="mt-1 text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
              {{ t("toolbox.jbDesc") }}
            </p>
          </div>
          <button
            type="button"
            :disabled="loadingDev"
            @click="loadDevOverview()"
            class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loadingDev }" />
            {{ t("toolbox.refresh") }}
          </button>
        </div>

        <div class="flex flex-wrap items-center gap-2 text-xs">
          <span class="font-medium text-slate-600 dark:text-slate-300">{{ t("toolbox.jbTargetLabel") }}</span>
          <input
            v-model="jbTargetBase"
            type="text"
            class="w-72 rounded-lg border border-slate-200 bg-slate-50 px-3 py-1.5 font-mono text-xs text-slate-800 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-100"
          />
        </div>

        <div v-if="loadingDev && !devOverview" class="py-8 text-center text-xs text-slate-400">
          <Loader2 class="mx-auto h-5 w-5 animate-spin" />
        </div>

        <div
          v-else-if="!devOverview || devOverview.jetbrainsIdes.length === 0"
          class="rounded-xl bg-slate-50 py-6 text-center text-xs text-slate-500 dark:bg-slate-950/60 dark:text-slate-400"
        >
          {{ t("toolbox.jbEmpty") }}
        </div>

        <div v-else class="space-y-3">
          <div
            v-for="ide in devOverview.jetbrainsIdes"
            :key="ide.folderName"
            class="rounded-xl border border-slate-100 bg-slate-50/70 p-4 dark:border-slate-800 dark:bg-slate-950/50"
          >
            <div class="flex flex-wrap items-center justify-between gap-3">
              <div>
                <div class="flex items-center gap-2">
                  <span class="text-sm font-semibold text-slate-900 dark:text-white">{{ ide.folderName }}</span>
                  <span
                    class="rounded-full px-2 py-0.5 text-[11px] font-medium"
                    :class="
                      ide.stage === 'migrated_clean'
                        ? 'bg-emerald-100 text-emerald-700 dark:bg-emerald-500/20 dark:text-emerald-300'
                        : ide.stage === 'ready_to_clean_old'
                          ? 'bg-sky-100 text-sky-700 dark:bg-sky-500/20 dark:text-sky-300'
                          : ide.stage === 'waiting_restart'
                            ? 'bg-amber-100 text-amber-700 dark:bg-amber-500/20 dark:text-amber-300'
                            : 'bg-slate-200 text-slate-700 dark:bg-slate-800 dark:text-slate-300'
                    "
                  >
                    {{
                      ide.stage === "not_configured"
                        ? t("toolbox.jbStageNotConfigured")
                        : ide.stage === "waiting_restart"
                          ? t("toolbox.jbStageWaitingRestart")
                          : ide.stage === "ready_to_clean_old"
                            ? t("toolbox.jbStageReady")
                            : t("toolbox.jbStageDone")
                    }}
                  </span>
                </div>
                <div class="mt-1 flex flex-wrap gap-3 text-[11px] text-slate-500 dark:text-slate-400 tabular-nums">
                  <span>{{ t("toolbox.jbOldCache", { size: formatBytes(ide.oldCacheBytes) }) }}</span>
                  <span v-if="ide.configuredSystemPath">
                    → {{ ide.configuredSystemPath }} ({{ t("toolbox.jbNewCache", { size: formatBytes(ide.newCacheBytes) }) }})
                  </span>
                </div>
                <div v-if="ide.isRunning" class="mt-1 text-[11px] text-amber-600 dark:text-amber-400">
                  {{ t("toolbox.jbRunningWarn") }}
                </div>
              </div>

              <div class="flex items-center gap-2 shrink-0">
                <button
                  v-if="ide.stage === 'not_configured'"
                  type="button"
                  :disabled="busyDevId === ide.folderName"
                  @click="applyJbStage1(ide.folderName)"
                  class="rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-indigo-700 disabled:opacity-50 cursor-pointer"
                >
                  {{ t("toolbox.jbApplyStage1") }}
                </button>
                <button
                  v-if="ide.stage === 'ready_to_clean_old'"
                  type="button"
                  :disabled="busyDevId === ide.folderName"
                  @click="runJbStage2Clean(ide.folderName)"
                  class="inline-flex items-center gap-1 rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 disabled:opacity-50 cursor-pointer"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                  {{ t("toolbox.jbCleanStage2") }}
                </button>
              </div>
            </div>
          </div>
        </div>
      </div>

      <!-- Package Managers & Local AI Env Vars -->
      <div class="rounded-2xl border border-slate-200 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900 space-y-4">
        <div>
          <h3 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
            <Cpu class="h-4 w-4 text-emerald-600 dark:text-emerald-400" />
            {{ t("toolbox.envTitle") }}
          </h3>
          <p class="mt-1 text-xs text-slate-500 dark:text-slate-400">
            {{ t("toolbox.envDesc") }}
          </p>
        </div>

        <div v-if="devOverview" class="divide-y divide-slate-100 dark:divide-slate-800">
          <div
            v-for="item in devOverview.envTargets"
            :key="item.id"
            class="flex flex-col md:flex-row md:items-center justify-between gap-3 py-3"
          >
            <div class="min-w-0">
              <div class="flex items-center gap-2">
                <span class="text-xs font-semibold text-slate-900 dark:text-white">{{ item.name }}</span>
                <code
                  v-if="item.envVarName"
                  class="rounded bg-slate-100 px-1.5 py-0.5 text-[10px] text-slate-600 dark:bg-slate-800 dark:text-slate-300"
                >
                  {{ item.envVarName }}
                </code>
                <span
                  class="rounded-full px-2 py-0.5 text-[10px] font-medium"
                  :class="
                    item.isMigratedOffC
                      ? 'bg-emerald-100 text-emerald-700 dark:bg-emerald-500/20 dark:text-emerald-300'
                      : 'bg-slate-100 text-slate-500 dark:bg-slate-800 dark:text-slate-400'
                  "
                >
                  {{ item.isMigratedOffC ? t("toolbox.envMigrated") : t("toolbox.envOnC") }}
                </span>
              </div>
              <div class="mt-0.5 text-[11px] text-slate-400 tabular-nums">
                C: {{ item.defaultCPath }} ({{ formatBytes(item.currentCBytes) }})
              </div>
            </div>

            <div class="flex items-center gap-2 shrink-0">
              <input
                v-model="envInputs[item.id]"
                type="text"
                class="w-60 rounded-lg border border-slate-200 bg-slate-50 px-2.5 py-1.5 font-mono text-[11px] text-slate-800 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-100"
              />
              <button
                type="button"
                :disabled="busyDevId === item.id"
                @click="applyEnvRelocation(item.id)"
                class="rounded-lg bg-slate-900 px-3 py-1.5 text-xs font-semibold text-white hover:bg-slate-800 dark:bg-indigo-600 dark:hover:bg-indigo-500 disabled:opacity-50 cursor-pointer"
              >
                {{ t("toolbox.envApply") }}
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- ==================== TAB 3: SAFE APPDATA JUNCTION MOVER ==================== -->
    <div v-else-if="subTab === 'appdata'" class="space-y-5">
      <div class="rounded-2xl border border-slate-200 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900 space-y-4">
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div class="max-w-3xl">
            <h3 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
              <ArrowRightLeft class="h-4 w-4 text-indigo-600 dark:text-indigo-400" />
              {{ t("toolbox.appdataTitle") }}
            </h3>
            <p class="mt-1 text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
              {{ t("toolbox.appdataDesc") }}
            </p>
          </div>

          <button
            type="button"
            :disabled="scanningAppData"
            @click="scanAppData()"
            class="inline-flex shrink-0 items-center gap-1.5 rounded-xl bg-indigo-600 px-4 py-2 text-xs font-semibold text-white hover:bg-indigo-700 disabled:opacity-50 cursor-pointer"
          >
            <Loader2 v-if="scanningAppData" class="h-3.5 w-3.5 animate-spin" />
            <Search v-else class="h-3.5 w-3.5" />
            {{ t("toolbox.appdataScanBtn") }}
          </button>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-3 text-xs">
          <div class="flex flex-wrap items-center gap-2">
            <span class="font-medium text-slate-600 dark:text-slate-300">{{ t("toolbox.appdataTargetLabel") }}</span>
            <input
              v-model="appDataTargetRoot"
              type="text"
              class="w-72 rounded-lg border border-slate-200 bg-slate-50 px-3 py-1.5 font-mono text-xs text-slate-800 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-100"
            />
          </div>

          <div class="flex flex-wrap items-center gap-2">
            <span class="text-slate-500 dark:text-slate-400">{{ t("toolbox.appdataThresholdLabel") }}</span>
            <div class="inline-flex rounded-lg border border-slate-200 bg-slate-50 p-0.5 dark:border-slate-700 dark:bg-slate-950">
              <button
                v-for="mb in appDataThresholds"
                :key="mb"
                type="button"
                :disabled="scanningAppData"
                @click="setAppDataThreshold(mb)"
                class="rounded-md px-2.5 py-1 text-xs font-medium transition-colors cursor-pointer disabled:opacity-50"
                :class="
                  appDataMinMb === mb
                    ? 'bg-indigo-600 text-white'
                    : 'text-slate-600 hover:text-slate-900 dark:text-slate-400 dark:hover:text-white'
                "
              >
                {{ mb === 0 ? t("toolbox.appdataThresholdAll") : `≥ ${mb} MB` }}
              </button>
            </div>
          </div>
        </div>

        <!-- Real-time Search Bar -->
        <div
          v-if="appDataOverview"
          class="flex flex-wrap items-center justify-between gap-3"
        >
          <div class="relative flex-1 min-w-[240px] max-w-md">
            <Search class="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-slate-400" />
            <input
              v-model="appDataSearchQuery"
              type="text"
              :placeholder="t('toolbox.appdataSearchPlaceholder')"
              class="w-full rounded-xl border border-slate-200 bg-slate-50/70 pl-9 pr-8 py-1.5 text-xs text-slate-800 outline-none focus:border-indigo-500 focus:bg-white dark:border-slate-700 dark:bg-slate-950 dark:text-slate-100"
            />
            <button
              v-if="appDataSearchQuery"
              type="button"
              @click="appDataSearchQuery = ''"
              class="absolute right-2.5 top-1/2 -translate-y-1/2 rounded p-0.5 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 cursor-pointer"
            >
              <X class="h-3.5 w-3.5" />
            </button>
          </div>
          <span class="text-[11px] text-slate-400 tabular-nums">
            {{
              t("toolbox.appdataMatchCount", {
                shown: filteredAppDataCandidates.length,
                total: appDataOverview.candidates.length,
              })
            }}
          </span>
        </div>

        <!-- Interrupted Migration Crash Recovery Banner -->
        <div
          v-if="appDataOverview && appDataOverview.interruptedItems.length > 0"
          class="rounded-xl border border-amber-300 bg-amber-50/90 p-4 space-y-3 dark:border-amber-800/80 dark:bg-amber-950/35"
        >
          <div class="flex items-start gap-2">
            <AlertTriangle class="h-4 w-4 shrink-0 mt-0.5 text-amber-600 dark:text-amber-400" />
            <div>
              <div class="text-xs font-bold text-amber-900 dark:text-amber-200">
                {{ t("toolbox.interruptedTitle", { count: appDataOverview.interruptedItems.length }) }}
              </div>
              <p class="mt-0.5 text-[11px] text-amber-800/90 dark:text-amber-300/90">
                {{ t("toolbox.interruptedDesc") }}
              </p>
            </div>
          </div>
          <div class="space-y-2">
            <div
              v-for="item in appDataOverview.interruptedItems"
              :key="item.remnantPath"
              class="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-amber-200/80 bg-white/90 px-3 py-2.5 dark:border-amber-900/60 dark:bg-slate-900/80"
            >
              <div class="min-w-0 flex-1">
                <div class="flex items-center gap-2">
                  <span class="text-xs font-bold text-slate-900 dark:text-white">{{ item.name }}</span>
                  <span class="text-[11px] font-semibold tabular-nums text-amber-700 dark:text-amber-300">
                    {{ formatBytes(item.sizeBytes) }}
                  </span>
                </div>
                <div class="mt-0.5 text-[11px] text-slate-600 dark:text-slate-300">
                  {{ locale === "en-US" ? item.summaryEn : item.summaryZh }}
                </div>
                <div class="mt-0.5 font-mono text-[10px] text-slate-400 truncate">
                  {{ item.remnantPath }}
                </div>
              </div>
              <button
                type="button"
                :disabled="recoveringPath === item.remnantPath"
                @click="recoverInterruptedItem(item)"
                class="inline-flex shrink-0 items-center gap-1.5 rounded-lg bg-amber-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-amber-700 disabled:opacity-50 cursor-pointer"
              >
                <Loader2 v-if="recoveringPath === item.remnantPath" class="h-3.5 w-3.5 animate-spin" />
                <RotateCcw v-else class="h-3.5 w-3.5" />
                {{ locale === "en-US" ? item.actionEn : item.actionZh }}
              </button>
            </div>
          </div>
        </div>

        <!-- Candidate folders list -->
        <div v-if="appDataOverview" class="space-y-2.5">
          <div
            v-if="filteredAppDataCandidates.length === 0"
            class="rounded-xl border border-dashed border-slate-200 bg-slate-50/60 py-10 px-4 text-center text-xs text-slate-500 dark:border-slate-800 dark:bg-slate-950/40 dark:text-slate-400"
          >
            {{ t("toolbox.appdataSearchEmpty") }}
          </div>
          <div
            v-for="cand in filteredAppDataCandidates"
            :key="cand.path"
            class="rounded-xl border p-3.5 transition-colors"
            :class="
              cand.blockedForJunction
                ? 'border-slate-200/80 bg-slate-50/70 dark:border-slate-800 dark:bg-slate-950/40'
                : 'border-slate-200 bg-white dark:border-slate-800 dark:bg-slate-900'
            "
          >
            <div class="flex flex-wrap items-center justify-between gap-3">
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="text-sm font-semibold text-slate-900 dark:text-white">{{ cand.name }}</span>
                  <span class="rounded bg-slate-100 px-1.5 py-0.5 text-[10px] font-medium text-slate-600 dark:bg-slate-800 dark:text-slate-300">
                    AppData\{{ cand.scope }}
                  </span>
                  <span
                    v-if="cand.isAlreadyJunction"
                    class="inline-flex items-center gap-1 rounded-full bg-sky-50 px-2 py-0.5 text-[10px] font-semibold text-sky-700 dark:bg-sky-500/15 dark:text-sky-300"
                  >
                    <Link2 class="h-3 w-3" />
                    {{ t("toolbox.appdataAlreadyLinked") }}
                  </span>
                  <span
                    v-else-if="cand.blockedForJunction"
                    class="inline-flex items-center gap-1 rounded-full bg-rose-50 px-2 py-0.5 text-[10px] font-semibold text-rose-700 dark:bg-rose-500/15 dark:text-rose-300"
                  >
                    <ShieldAlert class="h-3 w-3" />
                    {{ t("toolbox.appdataBlocked") }}
                  </span>
                  <span
                    v-else-if="cand.lockingProcesses.length > 0"
                    class="inline-flex items-center gap-1 rounded-full bg-amber-50 px-2 py-0.5 text-[10px] font-semibold text-amber-700 ring-1 ring-inset ring-amber-600/20 dark:bg-amber-500/15 dark:text-amber-300"
                  >
                    <Lock class="h-3 w-3" />
                    {{ t("toolbox.appdataLockedBadge") }} ({{ cand.lockingProcesses.length }})
                  </span>
                  <span
                    v-else
                    class="inline-flex items-center gap-1 rounded-full bg-emerald-50 px-2 py-0.5 text-[10px] font-semibold text-emerald-700 ring-1 ring-inset ring-emerald-600/20 dark:bg-emerald-500/15 dark:text-emerald-300"
                  >
                    <CheckCircle2 class="h-3 w-3" />
                    {{ t("toolbox.appdataUnlockedBadge") }}
                  </span>
                </div>

                <div class="mt-0.5 font-mono text-[11px] text-slate-400 truncate">
                  {{ cand.path }}
                  <span v-if="cand.junctionTarget" class="text-sky-500"> → {{ cand.junctionTarget }}</span>
                </div>
                <div
                  v-if="cand.blockReasonZh"
                  class="mt-1 text-[11px] text-slate-500 dark:text-slate-400"
                >
                  {{ locale === "en-US" ? cand.blockReasonEn : cand.blockReasonZh }}
                </div>

                <!-- Automatic Restart Manager lock details (always shown upfront when locked) -->
                <div
                  v-if="!cand.blockedForJunction && !cand.isAlreadyJunction && cand.lockingProcesses.length > 0"
                  class="mt-2 flex items-start gap-1.5 rounded-lg border border-amber-200/80 bg-amber-50 px-2.5 py-1.5 text-[11px] text-amber-800 dark:border-amber-900/60 dark:bg-amber-950/40 dark:text-amber-200"
                >
                  <Lock class="h-3.5 w-3.5 mt-0.5 shrink-0" />
                  <span>
                    {{ t("toolbox.appdataLockedWarn") }}
                    <strong>
                      {{
                        cand.lockingProcesses
                          .map((p) => `${p.appName || p.serviceName || "Process"} (PID ${p.pid})`)
                          .join("、")
                      }}
                    </strong>
                  </span>
                </div>
              </div>

              <div class="flex items-center gap-2 shrink-0">
                <div v-if="!cand.isAlreadyJunction" class="text-right mr-2">
                  <div class="text-sm font-bold tabular-nums text-slate-900 dark:text-white">
                    {{ formatBytes(cand.physicalBytes) }}
                  </div>
                  <div class="text-[10px] text-slate-400 tabular-nums">
                    {{ t("dashboard.filesUnit", { count: formatCount(cand.fileCount) }) }}
                  </div>
                </div>

                <button
                  type="button"
                  @click="store.openPath(cand.path)"
                  class="rounded-lg border border-slate-200 p-1.5 text-slate-500 hover:bg-slate-100 dark:border-slate-700 dark:hover:bg-slate-800 cursor-pointer"
                  :title="t('actions.openFolder')"
                >
                  <FolderOpen class="h-3.5 w-3.5" />
                </button>

                <template v-if="!cand.blockedForJunction && !cand.isAlreadyJunction">
                  <button
                    type="button"
                    :disabled="checkingLockPath === cand.path"
                    @click="checkLocksForAppData(cand)"
                    class="inline-flex items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
                  >
                    <RefreshCw
                      class="h-3 w-3"
                      :class="{ 'animate-spin': checkingLockPath === cand.path }"
                    />
                    {{ t("toolbox.appdataCheckLocks") }}
                  </button>
                  <button
                    type="button"
                    :disabled="isMigrating || cand.lockingProcesses.length > 0"
                    @click="startJunctionMigrate(cand)"
                    class="inline-flex items-center gap-1 rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 disabled:opacity-45 disabled:cursor-not-allowed cursor-pointer"
                  >
                    <ArrowRightLeft class="h-3.5 w-3.5" />
                    {{ t("toolbox.appdataMoveBtn") }}
                  </button>
                </template>
              </div>
            </div>
          </div>
        </div>
      </div>

      <!-- Active Junction Migrations & One-Click Restore -->
      <div class="rounded-2xl border border-slate-200 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900 space-y-3">
        <h3 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
          <RotateCcw class="h-4 w-4 text-emerald-600 dark:text-emerald-400" />
          {{ t("toolbox.appdataMovedList") }}
        </h3>

        <div
          v-if="!appDataOverview || appDataOverview.activeMigrations.length === 0"
          class="rounded-xl bg-slate-50 py-6 text-center text-xs text-slate-500 dark:bg-slate-950/60 dark:text-slate-400"
        >
          {{ t("toolbox.appdataNoMoved") }}
        </div>

        <div v-else class="space-y-2.5">
          <div
            v-for="item in appDataOverview.activeMigrations"
            :key="item.record.id"
            class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-slate-100 bg-slate-50/70 p-3.5 dark:border-slate-800 dark:bg-slate-950/50"
          >
            <div class="min-w-0">
              <div class="flex items-center gap-2">
                <span class="text-sm font-semibold text-slate-900 dark:text-white">{{ item.record.name }}</span>
                <span
                  class="rounded-full px-2 py-0.5 text-[10px] font-semibold"
                  :class="
                    item.sourceIsJunction && item.targetExists
                      ? 'bg-emerald-100 text-emerald-700 dark:bg-emerald-500/20 dark:text-emerald-300'
                      : 'bg-amber-100 text-amber-700 dark:bg-amber-500/20 dark:text-amber-300'
                  "
                >
                  {{
                    item.sourceIsJunction && item.targetExists
                      ? t("toolbox.appdataHealthy")
                      : t("toolbox.appdataBroken")
                  }}
                </span>
                <span class="text-xs font-bold tabular-nums text-slate-700 dark:text-slate-300">
                  {{ formatBytes(item.currentTargetBytes || item.record.sizeBytes) }}
                </span>
              </div>
              <div class="mt-0.5 font-mono text-[11px] text-slate-400">
                {{ item.record.sourcePath }} → {{ item.record.targetPath }}
              </div>
              <div class="mt-0.5 text-[10px] text-slate-400">
                {{ formatIsoDateTime(item.record.migratedAtUtc) }}
              </div>
            </div>

            <button
              type="button"
              :disabled="isMigrating || !item.targetExists"
              @click="restoreJunction(item.record.id, item.record.name, item.currentTargetBytes || item.record.sizeBytes)"
              class="inline-flex items-center gap-1.5 rounded-lg border border-indigo-200 bg-indigo-50 px-3 py-1.5 text-xs font-semibold text-indigo-700 hover:bg-indigo-100 disabled:opacity-50 dark:border-indigo-900 dark:bg-indigo-950/60 dark:text-indigo-300 cursor-pointer"
            >
              <RotateCcw class="h-3.5 w-3.5" />
              {{ t("toolbox.appdataRestoreBtn") }}
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- ==================== TAB 4: PERSONAL SHELL FOLDERS (FOOLPROOF NATIVE MOVE) ==================== -->
    <div v-else-if="subTab === 'personal'" class="space-y-4">
      <div class="rounded-2xl border border-slate-200 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900 space-y-4">
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div class="max-w-3xl">
            <h3 class="text-sm font-bold text-slate-900 dark:text-white">
              {{ t("toolbox.personalTitle") }}
            </h3>
            <p class="mt-1 text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
              {{ t("toolbox.personalDesc") }}
            </p>
          </div>

          <button
            type="button"
            :disabled="loadingPersonal"
            @click="loadPersonalFolders()"
            class="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loadingPersonal }" />
            {{ t("toolbox.refresh") }}
          </button>
        </div>

        <div class="rounded-xl bg-amber-50/80 p-3 text-xs text-amber-900 dark:bg-amber-950/35 dark:text-amber-200">
          {{ t("toolbox.personalSteps") }}
        </div>

        <div v-if="loadingPersonal && personalFolders.length === 0" class="py-10 text-center">
          <Loader2 class="mx-auto h-5 w-5 animate-spin text-indigo-600" />
        </div>

        <div v-else class="divide-y divide-slate-100 dark:divide-slate-800">
          <div
            v-for="folder in personalFolders"
            :key="folder.id"
            class="flex flex-col lg:flex-row lg:items-center justify-between gap-3 py-4"
          >
            <div class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-2">
                <span class="text-sm font-semibold text-slate-900 dark:text-white">
                  {{ locale === "en-US" ? folder.labelEn : folder.labelZh }}
                </span>
                <span
                  v-if="folder.onedriveManaged"
                  class="rounded-full bg-sky-100 px-2 py-0.5 text-[10px] font-semibold text-sky-700 dark:bg-sky-500/20 dark:text-sky-300"
                >
                  {{ t("toolbox.personalOneDrive") }}
                </span>
                <span
                  v-else
                  class="rounded-full px-2 py-0.5 text-[10px] font-semibold"
                  :class="
                    folder.onSystemDrive
                      ? 'bg-orange-100 text-orange-700 dark:bg-orange-500/20 dark:text-orange-300'
                      : 'bg-emerald-100 text-emerald-700 dark:bg-emerald-500/20 dark:text-emerald-300'
                  "
                >
                  {{ folder.onSystemDrive ? t("toolbox.personalOnC") : t("toolbox.personalMoved") }}
                </span>
                <span class="text-xs font-bold tabular-nums text-slate-700 dark:text-slate-200">
                  {{ formatBytes(folder.physicalBytes) }}
                </span>
                <span class="text-[11px] text-slate-400 tabular-nums">
                  ({{ t("dashboard.filesUnit", { count: formatCount(folder.fileCount) }) }})
                </span>
              </div>
              <div class="mt-0.5 font-mono text-[11px] text-slate-400 truncate">
                {{ folder.currentPath }}
              </div>
              <div
                v-if="folder.onedriveManaged"
                class="mt-1.5 text-[11px] text-sky-700 dark:text-sky-300"
              >
                {{ t("toolbox.personalOneDriveHint") }}
              </div>
            </div>

            <div class="flex flex-wrap items-center gap-2 shrink-0">
              <template v-if="folder.onSystemDrive && !folder.onedriveManaged">
                <input
                  v-model="personalTargetInputs[folder.id]"
                  type="text"
                  :placeholder="t('toolbox.personalTargetPlaceholder')"
                  class="w-56 rounded-lg border border-slate-200 bg-slate-50 px-2.5 py-1.5 font-mono text-[11px] text-slate-800 dark:border-slate-700 dark:bg-slate-950 dark:text-slate-100"
                />
                <button
                  type="button"
                  :disabled="isMigrating"
                  @click="requestPersonalMove(folder)"
                  class="inline-flex items-center gap-1 rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 disabled:opacity-50 cursor-pointer"
                >
                  <ArrowRightLeft class="h-3.5 w-3.5" />
                  {{ t("toolbox.personalMoveBtn") }}
                </button>
              </template>

              <button
                v-if="folder.canRestoreToDefault"
                type="button"
                :disabled="isMigrating"
                @click="restorePersonalFolder(folder)"
                class="inline-flex items-center gap-1 rounded-lg border border-indigo-200 bg-indigo-50 px-3 py-1.5 text-xs font-semibold text-indigo-700 hover:bg-indigo-100 dark:border-indigo-900 dark:bg-indigo-950/60 dark:text-indigo-300 cursor-pointer"
              >
                <RotateCcw class="h-3.5 w-3.5" />
                {{ t("toolbox.personalRestoreBtn") }}
              </button>

              <button
                type="button"
                @click="store.openPath(folder.currentPath)"
                class="inline-flex items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 py-1.5 text-xs font-medium text-indigo-600 hover:bg-indigo-50 dark:border-slate-700 dark:bg-slate-800 dark:text-indigo-400 cursor-pointer"
              >
                <ExternalLink class="h-3.5 w-3.5" />
                {{ t("actions.openFolder") }}
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- ==================== TAB 5: C: PARTITION EXPANSION ADVISOR & SAFE NATIVE EXPANDER ==================== -->
    <div v-else class="space-y-5">
      <div class="rounded-2xl border border-slate-200 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900 space-y-4">
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div class="max-w-3xl">
            <h3 class="text-sm font-bold text-slate-900 dark:text-white flex items-center gap-2">
              <Maximize2 class="h-4 w-4 text-indigo-600 dark:text-indigo-400" />
              {{ t("toolbox.partTitle") }}
            </h3>
            <p class="mt-1 text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
              {{ t("toolbox.partDesc") }}
            </p>
          </div>

          <div class="flex flex-wrap items-center gap-2 shrink-0">
            <button
              type="button"
              :disabled="loadingPartition"
              @click="loadPartitionLayout()"
              class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
            >
              <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': loadingPartition }" />
              {{ t("toolbox.refresh") }}
            </button>
            <button
              type="button"
              @click="openDiskMgmt()"
              class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-indigo-600 hover:bg-indigo-50 dark:border-slate-700 dark:bg-slate-800 dark:text-indigo-400 cursor-pointer"
            >
              <ExternalLink class="h-3.5 w-3.5" />
              {{ t("toolbox.partOpenDiskmgmt") }}
            </button>
          </div>
        </div>

        <!-- Loading spinner -->
        <div
          v-if="loadingPartition && !partitionOverview"
          class="flex items-center justify-center gap-2.5 rounded-xl border border-slate-200 bg-slate-50/70 py-14 text-xs text-slate-500 dark:border-slate-800 dark:bg-slate-950/50 dark:text-slate-400"
        >
          <Loader2 class="h-4 w-4 animate-spin text-indigo-600" />
          <span>{{ t("toolbox.partLoading") }}</span>
        </div>

        <template v-else-if="partitionOverview">
          <!-- Smart Verdict Hero Card -->
          <div
            class="rounded-2xl border p-4 space-y-3"
            :class="
              partitionOverview.canExtendNatively
                ? 'border-emerald-200 bg-emerald-50/70 dark:border-emerald-900/60 dark:bg-emerald-950/30'
                : partitionOverview.scenario === 'separate_physical_disk'
                  ? 'border-sky-200 bg-sky-50/70 dark:border-sky-900/60 dark:bg-sky-950/30'
                  : 'border-amber-200 bg-amber-50/70 dark:border-amber-900/60 dark:bg-amber-950/30'
            "
          >
            <div class="flex flex-wrap items-start justify-between gap-3">
              <div class="flex items-start gap-2.5 min-w-0 flex-1">
                <ShieldCheck
                  v-if="partitionOverview.canExtendNatively"
                  class="h-5 w-5 shrink-0 mt-0.5 text-emerald-600 dark:text-emerald-400"
                />
                <AlertTriangle
                  v-else
                  class="h-5 w-5 shrink-0 mt-0.5"
                  :class="
                    partitionOverview.scenario === 'separate_physical_disk'
                      ? 'text-sky-600 dark:text-sky-400'
                      : 'text-amber-600 dark:text-amber-400'
                  "
                />
                <div class="min-w-0">
                  <h4 class="text-sm font-bold text-slate-900 dark:text-white">
                    {{
                      locale === "en-US"
                        ? partitionOverview.verdictTitleEn
                        : partitionOverview.verdictTitleZh
                    }}
                  </h4>
                  <p class="mt-1 text-xs leading-relaxed text-slate-700 dark:text-slate-200">
                    {{
                      locale === "en-US"
                        ? partitionOverview.verdictDetailEn
                        : partitionOverview.verdictDetailZh
                    }}
                  </p>
                </div>
              </div>

              <!-- BitLocker Pre-Check Pill -->
              <div
                class="inline-flex shrink-0 items-center gap-1.5 rounded-full px-2.5 py-1 text-[11px] font-semibold"
                :class="
                  partitionOverview.bitlocker.status === 'on'
                    ? 'bg-rose-100 text-rose-800 dark:bg-rose-500/20 dark:text-rose-300'
                    : partitionOverview.bitlocker.status === 'suspended'
                      ? 'bg-amber-100 text-amber-800 dark:bg-amber-500/20 dark:text-amber-300'
                      : partitionOverview.bitlocker.status === 'off'
                        ? 'bg-emerald-100 text-emerald-800 dark:bg-emerald-500/20 dark:text-emerald-300'
                        : 'bg-slate-100 text-slate-700 dark:bg-slate-800 dark:text-slate-300'
                "
                :title="
                  locale === 'en-US'
                    ? partitionOverview.bitlocker.detailEn
                    : partitionOverview.bitlocker.detailZh
                "
              >
                <Lock class="h-3 w-3" />
                <span>{{ t("toolbox.partBitlockerLabel") }}</span>
                <span>
                  {{
                    partitionOverview.bitlocker.status === "on"
                      ? t("toolbox.partBitlockerOn")
                      : partitionOverview.bitlocker.status === "suspended"
                        ? t("toolbox.partBitlockerSuspended")
                        : partitionOverview.bitlocker.status === "off"
                          ? t("toolbox.partBitlockerOff")
                          : t("toolbox.partBitlockerUnknown")
                  }}
                </span>
              </div>
            </div>

            <!-- Action buttons tailored to scenario -->
            <div class="flex flex-wrap items-center gap-2 pt-0.5">
              <button
                v-if="partitionOverview.canExtendNatively"
                type="button"
                :disabled="extendingPartition"
                @click="runExtendSystemPartition()"
                class="inline-flex items-center gap-1.5 rounded-xl bg-emerald-600 px-4 py-2 text-xs font-semibold text-white shadow-xs hover:bg-emerald-700 disabled:opacity-50 cursor-pointer"
              >
                <Loader2 v-if="extendingPartition" class="h-3.5 w-3.5 animate-spin" />
                <Maximize2 v-else class="h-3.5 w-3.5" />
                <span>
                  {{
                    extendingPartition
                      ? t("toolbox.partExtendingBtn")
                      : t("toolbox.partExtendNowBtn", {
                          size: formatBytes(partitionOverview.nativeExtendableBytes),
                        })
                  }}
                </span>
              </button>

              <template v-else>
                <button
                  type="button"
                  @click="switchSubTab('appdata')"
                  class="inline-flex items-center gap-1.5 rounded-xl bg-indigo-600 px-3.5 py-2 text-xs font-semibold text-white hover:bg-indigo-700 cursor-pointer"
                >
                  <ArrowRightLeft class="h-3.5 w-3.5" />
                  {{ t("toolbox.partQuickAppDataBtn") }}
                </button>
                <button
                  type="button"
                  @click="switchSubTab('personal')"
                  class="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3.5 py-2 text-xs font-semibold text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
                >
                  <HardDrive class="h-3.5 w-3.5" />
                  {{ t("toolbox.partQuickPersonalBtn") }}
                </button>
              </template>
            </div>

            <!-- Numbered Safe Recommendations -->
            <div class="rounded-xl bg-white/80 p-3.5 dark:bg-slate-900/70">
              <div class="text-xs font-bold text-slate-800 dark:text-slate-200 mb-2">
                {{ t("toolbox.partStepsTitle") }}
              </div>
              <ol class="space-y-1.5 text-xs text-slate-700 dark:text-slate-300">
                <li
                  v-for="(step, idx) in locale === 'en-US'
                    ? partitionOverview.safeStepsEn
                    : partitionOverview.safeStepsZh"
                  :key="idx"
                  class="flex items-start gap-2 leading-relaxed"
                >
                  <span class="flex h-4.5 w-4.5 shrink-0 items-center justify-center rounded-full bg-indigo-600 text-[10px] font-bold text-white mt-0.5">
                    {{ idx + 1 }}
                  </span>
                  <span>{{ step }}</span>
                </li>
              </ol>
            </div>
          </div>

          <!-- Physical Disk Partition Maps -->
          <div class="space-y-4">
            <div
              v-for="disk in partitionOverview.disks"
              :key="disk.diskNumber"
              class="rounded-2xl border border-slate-200/90 bg-slate-50/50 p-4 space-y-3 dark:border-slate-800 dark:bg-slate-950/40"
            >
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex flex-wrap items-center gap-2">
                  <HardDrive class="h-4 w-4 text-indigo-600 dark:text-indigo-400" />
                  <span class="text-xs font-bold text-slate-900 dark:text-white">
                    {{
                      t("toolbox.partDiskHeader", {
                        num: disk.diskNumber,
                        name: disk.friendlyName || "Physical Disk",
                      })
                    }}
                  </span>
                  <span class="rounded bg-slate-200/80 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-slate-700 dark:bg-slate-800 dark:text-slate-300">
                    {{ disk.partitionStyle }} · {{ disk.busType }}
                  </span>
                  <span
                    v-if="disk.containsSystemDrive"
                    class="rounded-full bg-indigo-100 px-2 py-0.5 text-[10px] font-semibold text-indigo-700 dark:bg-indigo-500/20 dark:text-indigo-300"
                  >
                    {{ t("toolbox.partSystemDiskBadge") }}
                  </span>
                </div>
                <span class="text-xs font-bold tabular-nums text-slate-700 dark:text-slate-200">
                  {{ formatBytes(disk.sizeBytes) }}
                </span>
              </div>

              <!-- Horizontal Proportional Partition Bar -->
              <div class="flex h-12 w-full items-stretch gap-0.5 overflow-hidden rounded-xl border border-slate-200 bg-white p-1 dark:border-slate-800 dark:bg-slate-900">
                <div
                  v-for="(seg, sIdx) in disk.segments"
                  :key="`${disk.diskNumber}-${sIdx}`"
                  class="flex flex-col items-center justify-center overflow-hidden rounded-lg px-1.5 text-center transition-all"
                  :class="segmentBarClass(seg)"
                  :style="{ width: `${computeSegmentPercents(disk)[sIdx]}%` }"
                  :title="`${seg.label} · ${formatBytes(seg.sizeBytes)}${seg.freeBytes != null ? ` (${t('toolbox.partFreeShort', { size: formatBytes(seg.freeBytes) })})` : ''}`"
                >
                  <span class="truncate text-[11px] font-bold leading-tight max-w-full">
                    {{ seg.driveLetter ? `${seg.driveLetter}:` : seg.label }}
                  </span>
                  <span class="truncate text-[10px] opacity-85 tabular-nums max-w-full">
                    {{ formatBytes(seg.sizeBytes) }}
                  </span>
                </div>
              </div>

              <!-- Ordered Segment Detail Chips -->
              <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-2">
                <div
                  v-for="(seg, sIdx) in disk.segments"
                  :key="`chip-${disk.diskNumber}-${sIdx}`"
                  class="flex items-center justify-between gap-2 rounded-lg border px-2.5 py-1.5 text-[11px]"
                  :class="
                    seg.isAdjacentUnallocated
                      ? 'border-emerald-300 bg-emerald-50/80 dark:border-emerald-800 dark:bg-emerald-950/30'
                      : seg.isBlockingSystemExpand
                        ? 'border-amber-300 bg-amber-50/70 dark:border-amber-800 dark:bg-amber-950/30'
                        : 'border-slate-200/80 bg-white dark:border-slate-800 dark:bg-slate-900'
                  "
                >
                  <div class="flex items-center gap-1.5 min-w-0">
                    <span class="font-mono text-[10px] text-slate-400 shrink-0">#{{ sIdx + 1 }}</span>
                    <span class="font-semibold text-slate-800 dark:text-slate-200 truncate">
                      {{ seg.label }}
                    </span>
                    <span
                      v-if="seg.isBlockingSystemExpand"
                      class="shrink-0 rounded bg-amber-100 px-1.5 py-0.5 text-[9px] font-bold text-amber-800 dark:bg-amber-500/20 dark:text-amber-300"
                    >
                      {{ t("toolbox.partBlockingTag") }}
                    </span>
                    <span
                      v-else-if="seg.isAdjacentUnallocated"
                      class="shrink-0 rounded bg-emerald-100 px-1.5 py-0.5 text-[9px] font-bold text-emerald-800 dark:bg-emerald-500/20 dark:text-emerald-300"
                    >
                      {{ t("toolbox.partExtendableTag") }}
                    </span>
                  </div>
                  <div class="text-right shrink-0 tabular-nums">
                    <span class="font-bold text-slate-900 dark:text-white">{{ formatBytes(seg.sizeBytes) }}</span>
                    <span
                      v-if="seg.freeBytes != null && seg.kind !== 'unallocated'"
                      class="ml-1 text-[10px] text-slate-400"
                    >
                      ({{ t("toolbox.partFreeShort", { size: formatBytes(seg.freeBytes) }) }})
                    </span>
                  </div>
                </div>
              </div>
            </div>

            <!-- Legend -->
            <div class="flex flex-wrap items-center gap-4 px-1 text-[11px] text-slate-500 dark:text-slate-400">
              <span class="inline-flex items-center gap-1.5">
                <span class="h-2.5 w-2.5 rounded-xs bg-indigo-600" />
                {{ t("toolbox.partLegendSystem") }}
              </span>
              <span class="inline-flex items-center gap-1.5">
                <span class="h-2.5 w-2.5 rounded-xs bg-sky-500" />
                {{ t("toolbox.partLegendData") }}
              </span>
              <span class="inline-flex items-center gap-1.5">
                <span class="h-2.5 w-2.5 rounded-xs border border-dashed border-emerald-500 bg-emerald-100" />
                {{ t("toolbox.partLegendUnallocated") }}
              </span>
              <span class="inline-flex items-center gap-1.5">
                <span class="h-2.5 w-2.5 rounded-xs bg-slate-300 dark:bg-slate-700" />
                {{ t("toolbox.partLegendRecovery") }}
              </span>
            </div>
          </div>
        </template>
      </div>
    </div>

    <!-- Personal Folder Move Confirmation Modal -->
    <div
      v-if="pendingPersonalConfirm"
      class="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4"
    >
      <div class="w-full max-w-md rounded-2xl border border-slate-200 bg-white p-6 shadow-2xl dark:border-slate-800 dark:bg-slate-900 space-y-4">
        <div class="flex items-center gap-2.5">
          <ShieldCheck class="h-5 w-5 text-emerald-600" />
          <h3 class="text-sm font-bold text-slate-900 dark:text-white">
            {{ t("toolbox.personalConfirmTitle") }}
          </h3>
        </div>
        <p class="text-xs text-slate-600 dark:text-slate-300 leading-relaxed">
          {{
            t("toolbox.personalConfirmDesc", {
              name:
                locale === "en-US"
                  ? pendingPersonalConfirm.folder.labelEn
                  : pendingPersonalConfirm.folder.labelZh,
              size: formatBytes(pendingPersonalConfirm.folder.physicalBytes),
              target: pendingPersonalConfirm.target,
            })
          }}
        </p>
        <div class="flex justify-end gap-2 pt-2">
          <button
            type="button"
            @click="pendingPersonalConfirm = null"
            class="rounded-lg border border-slate-200 bg-white px-4 py-2 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
          >
            {{ t("actions.cancel") }}
          </button>
          <button
            type="button"
            @click="confirmPersonalMove()"
            class="rounded-lg bg-emerald-600 px-4 py-2 text-xs font-semibold text-white hover:bg-emerald-700 cursor-pointer"
          >
            {{ t("toolbox.personalMoveBtn") }}
          </button>
        </div>
      </div>
    </div>

    <!-- Live Migration / Restore Progress Modal (with Pause / Resume / Cancel) -->
    <div
      v-if="isMigrating && migrationProgress"
      class="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4"
    >
      <div class="w-full max-w-md rounded-2xl border border-slate-200 bg-white p-6 shadow-2xl dark:border-slate-800 dark:bg-slate-900 space-y-4">
        <div class="flex items-center gap-3">
          <Loader2 class="h-5 w-5 animate-spin text-emerald-600" />
          <div>
            <h3 class="text-sm font-bold text-slate-900 dark:text-white">
              {{
                migrationProgress.operation === "restore"
                  ? t("toolbox.migRestoreTitle")
                  : t("toolbox.migProgressTitle")
              }}
            </h3>
            <p class="text-xs text-slate-500">
              {{ migrationProgress.name }} · {{ migrationProgress.phase }}
            </p>
          </div>
        </div>

        <div>
          <div class="h-2.5 w-full overflow-hidden rounded-full bg-slate-100 dark:bg-slate-800">
            <div
              class="h-full rounded-full bg-emerald-500 transition-all duration-200"
              :style="{ width: `${migPercent()}%` }"
            />
          </div>
          <div class="mt-2 flex items-center justify-between text-xs text-slate-500 tabular-nums">
            <span>
              {{ formatBytes(migrationProgress.copiedBytes) }} /
              {{ formatBytes(migrationProgress.totalBytes) }} ({{ migPercent() }}%)
            </span>
            <span v-if="migrationProgress.speedBytesPerSec > 0">
              {{
                t("toolbox.migSpeed", {
                  speed: formatBytes(migrationProgress.speedBytesPerSec),
                  eta: migrationProgress.etaSecs,
                })
              }}
            </span>
          </div>
        </div>

        <div class="flex items-center justify-end gap-2 pt-1">
          <button
            type="button"
            :disabled="isCancellingMigration"
            @click="togglePauseMigration()"
            class="inline-flex items-center gap-1 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
          >
            <Play v-if="migrationPaused" class="h-3.5 w-3.5" />
            <Pause v-else class="h-3.5 w-3.5" />
            {{ migrationPaused ? t("toolbox.migResume") : t("toolbox.migPause") }}
          </button>
          <button
            type="button"
            :disabled="isCancellingMigration"
            @click="cancelMigration()"
            class="inline-flex items-center gap-1 rounded-lg bg-rose-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-rose-700 disabled:opacity-60 cursor-pointer"
          >
            <Loader2 v-if="isCancellingMigration" class="h-3.5 w-3.5 animate-spin" />
            {{ isCancellingMigration ? t("toolbox.migCancelling") : t("toolbox.migCancel") }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
