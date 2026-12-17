<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import {
  ArrowRightLeft,
  CheckSquare,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  ShieldCheck,
  Trash2,
  XSquare,
} from "@lucide/vue";
import { api } from "@/api/tauri";
import RuleCard from "@/components/RuleCard.vue";
import { useDiskWiseStore } from "@/stores/diskwiseStore";
import type {
  EvaluatedRule,
  MigrationProgressEvent,
  RuleCategory,
  SafetyTier,
} from "@/types/diskwise";
import { formatBytes, formatCount } from "@/utils/format";

const store = useDiskWiseStore();
const { t, locale } = useI18n();

const categoryFilter = ref<RuleCategory | "all">("all");

// Safe 1-click OEM driver backup relocation state
const pendingOemRule = ref<EvaluatedRule | null>(null);
const oemTargetRoot = ref<string>("D:\\DiskWise\\OEM_Drivers_Backup");
const isMovingOem = ref(false);
const isCancellingOem = ref(false);
const oemPaused = ref(false);
const oemProgress = ref<MigrationProgressEvent | null>(null);
let unlistenMigration: (() => void) | null = null;

async function openOemMigrateConfirm(rule: EvaluatedRule) {
  if (isMovingOem.value) return;
  try {
    oemTargetRoot.value = await api.getSuggestedOemBackupRoot();
  } catch {
    oemTargetRoot.value = "D:\\DiskWise\\OEM_Drivers_Backup";
  }
  pendingOemRule.value = rule;
}

function oemProgressPercent(): number {
  const p = oemProgress.value;
  if (!p || p.totalBytes === 0) return 8;
  return Math.min(100, Math.round((p.copiedBytes / p.totalBytes) * 100));
}

async function startOemMigrate() {
  const rule = pendingOemRule.value;
  if (!rule || isMovingOem.value) return;
  const targetRoot = oemTargetRoot.value.trim();
  if (!targetRoot) return;

  pendingOemRule.value = null;
  isMovingOem.value = true;
  isCancellingOem.value = false;
  oemPaused.value = false;
  oemProgress.value = {
    operation: "migrate",
    name: rule.targets[0]?.path.split(/[\\/]/).pop() || "OEM Backup",
    phase: "preflight",
    copiedBytes: 0,
    totalBytes: rule.totalPhysicalBytes,
    speedBytesPerSec: 0,
    etaSecs: 0,
    paused: false,
  };

  try {
    const paths = rule.targets.map((tgt) => tgt.path);
    const bundle = await api.migrateOemDriverBackups(paths, targetRoot);
    if (bundle.diagnostics) {
      store.diagnostics = bundle.diagnostics;
    }
    if (bundle.drives.length > 0) {
      store.drives = bundle.drives;
    }
    store.showToast(
      locale.value === "en-US" ? bundle.result.noteEn : bundle.result.noteZh,
      "ok",
      7000
    );
  } catch (e) {
    store.showToast(String(e), "err", 6500);
  } finally {
    isMovingOem.value = false;
    isCancellingOem.value = false;
    oemProgress.value = null;
  }
}

async function togglePauseOemMove() {
  oemPaused.value = !oemPaused.value;
  await api.setMigrationPaused(oemPaused.value);
}

async function cancelOemMove() {
  if (isCancellingOem.value) return;
  isCancellingOem.value = true;
  await api.cancelMigration();
}

onMounted(async () => {
  unlistenMigration = await api.onMigrationProgress((evt) => {
    if (isMovingOem.value) {
      oemProgress.value = evt;
    }
  });
});

onUnmounted(() => {
  if (unlistenMigration) unlistenMigration();
});

const tierTabs: Array<{ id: SafetyTier | "all"; labelKey: string }> = [
  { id: "all", labelKey: "tiers.all" },
  { id: "safe", labelKey: "tiers.safeShort" },
  { id: "rebuildable", labelKey: "tiers.rebuildableShort" },
  { id: "guided", labelKey: "tiers.guidedShort" },
  { id: "protected", labelKey: "tiers.protectedShort" },
];

const categoryTabs: Array<RuleCategory | "all"> = [
  "all",
  "windows_system",
  "office_social",
  "browser",
  "gaming_gpu",
  "developer",
];

const filteredRules = computed(() => {
  if (!store.diagnostics) return [];
  return store.diagnostics.rules.filter((r) => {
    if (store.cleanupTierFilter !== "all" && r.tier !== store.cleanupTierFilter) {
      return false;
    }
    if (categoryFilter.value !== "all" && r.category !== categoryFilter.value) {
      return false;
    }
    return true;
  });
});

function tierCount(tier: SafetyTier | "all"): number {
  if (!store.diagnostics) return 0;
  if (tier === "all") return store.diagnostics.rules.length;
  return store.diagnostics.rules.filter((r) => r.tier === tier).length;
}

const activeTierHint = computed(() => {
  if (store.cleanupTierFilter === "all") return null;
  return t(`tiers.${store.cleanupTierFilter}Hint`);
});
</script>

<template>
  <div class="flex flex-col h-full">
    <!-- Empty state before first scan -->
    <div
      v-if="!store.diagnostics"
      class="flex flex-col items-center justify-center rounded-2xl border border-dashed border-slate-300 bg-white/80 py-20 px-6 text-center dark:border-slate-800 dark:bg-slate-900/60"
    >
      <div class="flex h-12 w-12 items-center justify-center rounded-2xl bg-indigo-50 text-indigo-600 dark:bg-indigo-500/15 dark:text-indigo-400">
        <ShieldCheck class="h-6 w-6" />
      </div>
      <h2 class="mt-4 text-base font-semibold text-slate-900 dark:text-white">
        {{ t("cleanup.emptyTitle") }}
      </h2>
      <p class="mt-1.5 max-w-md text-xs text-slate-500 dark:text-slate-400">
        {{ t("cleanup.emptyDesc") }}
      </p>
      <button
        type="button"
        @click="store.startScan()"
        class="mt-5 inline-flex items-center gap-2 rounded-xl bg-indigo-600 px-5 py-2.5 text-xs font-semibold text-white hover:bg-indigo-700 cursor-pointer"
      >
        <Play class="h-3.5 w-3.5 fill-current" />
        {{ t("actions.startScan") }}
      </button>
    </div>

    <template v-else>
      <!-- Filter Controls -->
      <div class="space-y-3 mb-4 shrink-0">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <!-- Tier Tabs -->
          <div class="flex flex-wrap items-center gap-1.5">
            <button
              v-for="tab in tierTabs"
              :key="tab.id"
              type="button"
              @click="store.cleanupTierFilter = tab.id"
              class="inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition-colors cursor-pointer"
              :class="
                store.cleanupTierFilter === tab.id
                  ? 'bg-slate-900 text-white dark:bg-indigo-600'
                  : 'bg-white text-slate-600 border border-slate-200 hover:bg-slate-50 dark:bg-slate-900 dark:text-slate-300 dark:border-slate-800 dark:hover:bg-slate-800'
              "
            >
              <span>{{ t(tab.labelKey) }}</span>
              <span
                class="rounded-full px-1.5 py-0.2 text-[10px] tabular-nums"
                :class="
                  store.cleanupTierFilter === tab.id
                    ? 'bg-white/20 text-white'
                    : 'bg-slate-100 text-slate-500 dark:bg-slate-800 dark:text-slate-400'
                "
              >
                {{ tierCount(tab.id) }}
              </span>
            </button>
          </div>

          <!-- Quick actions -->
          <div class="flex items-center gap-2">
            <button
              type="button"
              @click="store.selectAllSafe()"
              class="inline-flex items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 py-1.5 text-xs font-medium text-slate-600 hover:bg-slate-50 dark:border-slate-800 dark:bg-slate-900 dark:text-slate-300 cursor-pointer"
            >
              <CheckSquare class="h-3.5 w-3.5 text-emerald-600" />
              {{ t("actions.selectAllSafe") }}
            </button>
            <button
              type="button"
              @click="store.clearSelection()"
              class="inline-flex items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 py-1.5 text-xs font-medium text-slate-600 hover:bg-slate-50 dark:border-slate-800 dark:bg-slate-900 dark:text-slate-300 cursor-pointer"
            >
              <XSquare class="h-3.5 w-3.5 text-slate-400" />
              {{ t("actions.clearSelection") }}
            </button>
            <button
              type="button"
              :disabled="store.isRefreshingPreflight"
              @click="store.refreshPreflight()"
              class="inline-flex items-center gap-1.5 rounded-lg border border-indigo-200 bg-indigo-50 px-3 py-1.5 text-xs font-medium text-indigo-700 hover:bg-indigo-100 disabled:opacity-50 dark:border-indigo-900 dark:bg-indigo-950/50 dark:text-indigo-300 cursor-pointer"
            >
              <RefreshCw
                class="h-3.5 w-3.5"
                :class="{ 'animate-spin': store.isRefreshingPreflight }"
              />
              {{ t("actions.refreshPreflight") }}
            </button>
          </div>
        </div>

        <!-- Category chips -->
        <div class="flex flex-wrap items-center gap-1.5">
          <button
            v-for="cat in categoryTabs"
            :key="cat"
            type="button"
            @click="categoryFilter = cat"
            class="rounded-full px-2.5 py-1 text-[11px] font-medium transition-colors cursor-pointer"
            :class="
              categoryFilter === cat
                ? 'bg-indigo-100 text-indigo-800 dark:bg-indigo-500/25 dark:text-indigo-200'
                : 'bg-slate-100 text-slate-600 hover:bg-slate-200/70 dark:bg-slate-800/80 dark:text-slate-400 dark:hover:bg-slate-800'
            "
          >
            {{ t(`categories.${cat}`) }}
          </button>
        </div>

        <!-- Contextual tier hint -->
        <div
          v-if="activeTierHint"
          class="rounded-xl bg-slate-100/80 px-3.5 py-2 text-xs text-slate-600 dark:bg-slate-900 dark:text-slate-400"
        >
          {{ activeTierHint }}
        </div>
      </div>

      <!-- Rules List -->
      <div class="flex-1 space-y-3 pb-28">
        <div
          v-if="filteredRules.length === 0"
          class="rounded-xl border border-slate-200 bg-white py-12 text-center text-xs text-slate-500 dark:border-slate-800 dark:bg-slate-900 dark:text-slate-400"
        >
          {{ t("cleanup.noMatches") }}
        </div>

        <RuleCard
          v-for="rule in filteredRules"
          :key="rule.id"
          :rule="rule"
          :checked="store.selectedRuleIds.includes(rule.id)"
          @toggle="store.toggleRuleSelection"
          @open-path="store.openPath"
          @launch-cleanmgr="store.launchCleanmgr(t('actions.cleanmgrToast'))"
          @open-storage="store.openStorageSettings()"
          @open-apps="store.openAppsSettings()"
          @deep-clean-upgrade="store.launchFailedUpgradeCleanup(t('actions.deepUpgradeToast'))"
          @relaunch-admin="store.relaunchAsAdmin()"
          @migrate-oem="openOemMigrateConfirm"
          @goto-toolbox="(sub) => store.navigateToToolbox(sub)"
        />
      </div>

      <!-- Sticky Bottom Action Bar -->
      <div
        class="fixed bottom-4 left-[244px] right-6 z-30 rounded-2xl border border-slate-200/90 bg-white/95 backdrop-blur-md px-5 py-3.5 shadow-xl dark:border-slate-700/80 dark:bg-slate-900/95"
      >
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div class="space-y-1">
            <div class="text-sm font-bold text-slate-900 dark:text-white tabular-nums">
              {{
                t("cleanup.selectedSummary", {
                  count: store.selectedRules.length,
                  size: formatBytes(store.selectedTotalBytes),
                })
              }}
            </div>
            <div class="flex flex-wrap items-center gap-3 text-[11px] text-slate-500 dark:text-slate-400">
              <span>{{ t("cleanup.modeLabel") }}</span>
              <label class="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="radio"
                  value="permanent"
                  v-model="store.deleteMode"
                  class="accent-emerald-600"
                />
                <span>{{ t("cleanup.modePermanent") }}</span>
              </label>
              <label class="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="radio"
                  value="recycle_bin"
                  v-model="store.deleteMode"
                  class="accent-emerald-600"
                />
                <span>{{ t("cleanup.modeRecycle") }}</span>
              </label>
            </div>
          </div>

          <button
            type="button"
            :disabled="store.selectedRules.length === 0 || store.isCleaning"
            @click="store.showConfirmModal = true"
            class="inline-flex items-center gap-2 rounded-xl bg-emerald-600 px-5 py-2.5 text-xs font-semibold text-white shadow-sm hover:bg-emerald-700 disabled:opacity-40 disabled:cursor-not-allowed transition-colors cursor-pointer"
          >
            <Trash2 class="h-4 w-4" />
            {{ t("actions.cleanSelected") }}
          </button>
        </div>
      </div>
    </template>

    <!-- OEM Factory Driver Backup Relocation Confirmation Modal -->
    <div
      v-if="pendingOemRule"
      class="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4"
    >
      <div class="w-full max-w-lg rounded-2xl border border-slate-200 bg-white p-6 shadow-2xl dark:border-slate-800 dark:bg-slate-900 space-y-4">
        <div class="flex items-center gap-2.5">
          <div class="flex h-8 w-8 items-center justify-center rounded-xl bg-emerald-100 text-emerald-700 dark:bg-emerald-500/20 dark:text-emerald-300">
            <ArrowRightLeft class="h-4 w-4" />
          </div>
          <h3 class="text-sm font-bold text-slate-900 dark:text-white">
            {{ t("cleanup.oemMoveConfirmTitle") }}
          </h3>
        </div>

        <p class="text-xs text-slate-600 dark:text-slate-300 leading-relaxed">
          {{
            t("cleanup.oemMoveConfirmDesc", {
              size: formatBytes(pendingOemRule.totalPhysicalBytes),
              files: formatCount(pendingOemRule.totalFiles),
            })
          }}
        </p>

        <div class="rounded-xl border border-slate-100 bg-slate-50/70 p-3 space-y-1.5 dark:border-slate-800 dark:bg-slate-950/50">
          <div
            v-for="tgt in pendingOemRule.targets"
            :key="tgt.path"
            class="flex items-center justify-between gap-2 text-xs"
          >
            <span class="font-mono text-[11px] text-slate-700 dark:text-slate-300 truncate">{{ tgt.path }}</span>
            <span class="font-bold tabular-nums text-slate-900 dark:text-white shrink-0">
              {{ formatBytes(tgt.physicalBytes) }}
            </span>
          </div>
        </div>

        <div class="space-y-1.5">
          <label class="block text-xs font-semibold text-slate-700 dark:text-slate-300">
            {{ t("cleanup.oemMoveTargetLabel") }}
          </label>
          <input
            v-model="oemTargetRoot"
            type="text"
            class="w-full rounded-xl border border-slate-200 bg-slate-50 px-3 py-2 font-mono text-xs text-slate-800 outline-none focus:border-emerald-500 focus:bg-white dark:border-slate-700 dark:bg-slate-950 dark:text-slate-100"
          />
        </div>

        <div class="flex justify-end gap-2 pt-1">
          <button
            type="button"
            @click="pendingOemRule = null"
            class="rounded-xl border border-slate-200 bg-white px-4 py-2 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
          >
            {{ t("actions.cancel") }}
          </button>
          <button
            type="button"
            @click="startOemMigrate()"
            class="inline-flex items-center gap-1.5 rounded-xl bg-emerald-600 px-4 py-2 text-xs font-semibold text-white hover:bg-emerald-700 cursor-pointer"
          >
            <ArrowRightLeft class="h-3.5 w-3.5" />
            {{ t("cleanup.oemMoveStartBtn") }}
          </button>
        </div>
      </div>
    </div>

    <!-- Live OEM Relocation Progress Modal (Pause / Resume / Cancel) -->
    <div
      v-if="isMovingOem && oemProgress"
      class="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4"
    >
      <div class="w-full max-w-md rounded-2xl border border-slate-200 bg-white p-6 shadow-2xl dark:border-slate-800 dark:bg-slate-900 space-y-4">
        <div class="flex items-center gap-3">
          <Loader2 class="h-5 w-5 animate-spin text-emerald-600" />
          <div>
            <h3 class="text-sm font-bold text-slate-900 dark:text-white">
              {{ t("cleanup.oemMoveProgressTitle") }}
            </h3>
            <p class="text-xs text-slate-500">
              {{ oemProgress.name }} · {{ oemProgress.phase }}
            </p>
          </div>
        </div>

        <div>
          <div class="h-2.5 w-full overflow-hidden rounded-full bg-slate-100 dark:bg-slate-800">
            <div
              class="h-full rounded-full bg-emerald-500 transition-all duration-200"
              :style="{ width: `${oemProgressPercent()}%` }"
            />
          </div>
          <div class="mt-2 flex items-center justify-between text-xs text-slate-500 tabular-nums">
            <span>
              {{ formatBytes(oemProgress.copiedBytes) }} /
              {{ formatBytes(oemProgress.totalBytes) }} ({{ oemProgressPercent() }}%)
            </span>
            <span v-if="oemProgress.speedBytesPerSec > 0">
              {{
                t("toolbox.migSpeed", {
                  speed: formatBytes(oemProgress.speedBytesPerSec),
                  eta: oemProgress.etaSecs,
                })
              }}
            </span>
          </div>
        </div>

        <div class="flex items-center justify-end gap-2 pt-1">
          <button
            type="button"
            :disabled="isCancellingOem"
            @click="togglePauseOemMove()"
            class="inline-flex items-center gap-1 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 disabled:opacity-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
          >
            <Play v-if="oemPaused" class="h-3.5 w-3.5" />
            <Pause v-else class="h-3.5 w-3.5" />
            {{ oemPaused ? t("toolbox.migResume") : t("toolbox.migPause") }}
          </button>
          <button
            type="button"
            :disabled="isCancellingOem"
            @click="cancelOemMove()"
            class="inline-flex items-center gap-1 rounded-lg bg-rose-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-rose-700 disabled:opacity-60 cursor-pointer"
          >
            <Loader2 v-if="isCancellingOem" class="h-3.5 w-3.5 animate-spin" />
            {{ isCancellingOem ? t("toolbox.migCancelling") : t("toolbox.migCancel") }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
