<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import {
  AlertTriangle,
  ArrowRight,
  Cloud,
  FolderOpen,
  FolderSearch,
  HardDrive,
  Info,
  Link2,
  Loader2,
  Play,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Square,
} from "@lucide/vue";
import { useDiskWiseStore } from "@/stores/diskwiseStore";
import { formatBytes, formatCount, formatDuration } from "@/utils/format";

const store = useDiskWiseStore();
const { t, locale } = useI18n();

const usedPct = computed(() => {
  const d = store.currentDrive;
  if (!d || d.totalBytes === 0) return 0;
  return Math.round((d.usedBytes / d.totalBytes) * 100);
});

const headline = computed(() => {
  if (!store.diagnostics) return "";
  return locale.value === "en-US"
    ? store.diagnostics.headlineEn
    : store.diagnostics.headlineZh;
});

const topDirs = computed(() => {
  if (!store.scanSummary) return [];
  return store.scanSummary.topDirectories.slice(0, 10);
});

const maxTopDirBytes = computed(() =>
  topDirs.value.length > 0 ? Math.max(topDirs.value[0].physicalBytes, 1) : 1
);

const insightByPath = computed(() => {
  const map = new Map<string, (typeof store.dirInsights)[number]>();
  for (const ins of store.dirInsights) {
    map.set(ins.path.toLowerCase(), ins);
  }
  return map;
});

const isSystemScan = computed(
  () => store.scanSummary?.drive.isSystemDrive ?? true
);

const dirBarColors = [
  "bg-indigo-500",
  "bg-sky-500",
  "bg-emerald-500",
  "bg-amber-500",
  "bg-violet-500",
  "bg-teal-500",
  "bg-rose-500",
  "bg-slate-500",
];
</script>

<template>
  <div class="space-y-6 pb-8">
    <!-- Error banner -->
    <div
      v-if="store.scanError"
      class="rounded-xl border border-rose-200 bg-rose-50 p-4 text-xs text-rose-700 dark:border-rose-900/60 dark:bg-rose-950/40 dark:text-rose-300"
    >
      {{ store.scanError }}
    </div>

    <!-- State 1: Scanning live progress view -->
    <div
      v-if="store.isScanning"
      class="rounded-2xl border border-indigo-200/80 bg-white p-8 shadow-xs dark:border-indigo-900/50 dark:bg-slate-900"
    >
      <div class="flex items-center justify-between gap-4">
        <div class="flex items-center gap-3">
          <div class="flex h-11 w-11 items-center justify-center rounded-xl bg-indigo-50 text-indigo-600 dark:bg-indigo-500/15 dark:text-indigo-400">
            <Loader2 class="h-6 w-6 animate-spin" />
          </div>
          <div>
            <h2 class="text-lg font-bold text-slate-900 dark:text-white">
              {{ t("dashboard.scanningTitle", { root: store.selectedRoot }) }}
            </h2>
            <p class="mt-0.5 max-w-xl truncate font-mono text-xs text-slate-500 dark:text-slate-400">
              {{ store.scanProgress?.currentPath || store.selectedRoot }}
            </p>
          </div>
        </div>

        <button
          type="button"
          @click="store.cancelScan()"
          class="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-4 py-2 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
        >
          <Square class="h-3.5 w-3.5 fill-current" />
          {{ t("actions.cancelScan") }}
        </button>
      </div>

      <!-- Indeterminate animated bar -->
      <div class="mt-6 h-2 w-full overflow-hidden rounded-full bg-slate-100 dark:bg-slate-800">
        <div class="h-full w-1/3 animate-pulse rounded-full bg-gradient-to-r from-indigo-500 via-sky-500 to-emerald-500" />
      </div>

      <div class="mt-6 grid grid-cols-2 sm:grid-cols-4 gap-4">
        <div class="rounded-xl bg-slate-50 p-3.5 dark:bg-slate-950/60">
          <div class="text-[11px] text-slate-500 dark:text-slate-400">{{ t("dashboard.scannedFiles") }}</div>
          <div class="mt-1 text-lg font-bold tabular-nums text-slate-900 dark:text-white">
            {{ formatCount(store.scanProgress?.scannedFiles ?? 0) }}
          </div>
        </div>
        <div class="rounded-xl bg-slate-50 p-3.5 dark:bg-slate-950/60">
          <div class="text-[11px] text-slate-500 dark:text-slate-400">{{ t("dashboard.scannedDirs") }}</div>
          <div class="mt-1 text-lg font-bold tabular-nums text-slate-900 dark:text-white">
            {{ formatCount(store.scanProgress?.scannedDirs ?? 0) }}
          </div>
        </div>
        <div class="rounded-xl bg-slate-50 p-3.5 dark:bg-slate-950/60">
          <div class="text-[11px] text-slate-500 dark:text-slate-400">{{ t("dashboard.scannedVolume") }}</div>
          <div class="mt-1 text-lg font-bold tabular-nums text-indigo-600 dark:text-indigo-400">
            {{ formatBytes(store.scanProgress?.scannedBytes ?? 0) }}
          </div>
        </div>
        <div class="rounded-xl bg-slate-50 p-3.5 dark:bg-slate-950/60">
          <div class="text-[11px] text-slate-500 dark:text-slate-400">{{ t("dashboard.elapsed") }}</div>
          <div class="mt-1 text-lg font-bold tabular-nums text-slate-900 dark:text-white">
            {{ formatDuration(store.scanProgress?.elapsedMs ?? 0) }}
          </div>
        </div>
      </div>
    </div>

    <!-- State 2: Initial welcome / pre-scan hero -->
    <template v-else-if="!store.scanSummary || !store.diagnostics">
      <div class="rounded-2xl border border-slate-200/90 bg-white p-8 shadow-xs dark:border-slate-800 dark:bg-slate-900">
        <div class="flex flex-col lg:flex-row lg:items-center lg:justify-between gap-6">
          <div class="max-w-2xl">
            <div class="inline-flex items-center gap-1.5 rounded-full bg-indigo-50 px-3 py-1 text-xs font-medium text-indigo-700 dark:bg-indigo-500/15 dark:text-indigo-300">
              <Sparkles class="h-3.5 w-3.5" />
              {{ t("app.tagline") }}
            </div>
            <h1 class="mt-3 text-2xl font-bold tracking-tight text-slate-900 dark:text-white">
              {{ t("dashboard.heroTitle") }}
            </h1>
            <p class="mt-2 text-sm text-slate-600 dark:text-slate-400 leading-relaxed">
              {{ t("dashboard.heroDesc") }}
            </p>
          </div>

          <button
            type="button"
            @click="store.startScan()"
            class="inline-flex shrink-0 items-center justify-center gap-2 rounded-xl bg-indigo-600 px-6 py-3.5 text-sm font-semibold text-white shadow-md shadow-indigo-600/20 hover:bg-indigo-700 transition-all cursor-pointer"
          >
            <Play class="h-4 w-4 fill-current" />
            {{ t("actions.startScan") }} ({{ store.selectedRoot }})
          </button>
        </div>

        <!-- Current Drive Gauge -->
        <div
          v-if="store.currentDrive"
          class="mt-6 rounded-xl border border-slate-100 bg-slate-50/80 p-4 dark:border-slate-800 dark:bg-slate-950/60"
        >
          <div class="flex items-center justify-between text-xs">
            <div class="flex items-center gap-2 font-semibold text-slate-800 dark:text-slate-200">
              <HardDrive class="h-4 w-4 text-indigo-600 dark:text-indigo-400" />
              <span>
                {{ store.currentDrive.rootPath }}
                <span v-if="store.currentDrive.label" class="font-normal text-slate-500">
                  ({{ store.currentDrive.label }})
                </span>
              </span>
              <span
                v-if="store.currentDrive.isSystemDrive"
                class="rounded bg-indigo-100 px-1.5 py-0.5 text-[10px] font-semibold text-indigo-700 dark:bg-indigo-500/20 dark:text-indigo-300"
              >
                {{ t("drive.systemBadge") }}
              </span>
            </div>
            <div class="text-slate-500 dark:text-slate-400 tabular-nums">
              {{
                t("drive.freeOf", {
                  free: formatBytes(store.currentDrive.freeBytes),
                  total: formatBytes(store.currentDrive.totalBytes),
                })
              }}
              · {{ t("drive.usedPct", { pct: usedPct }) }}
            </div>
          </div>
          <div class="mt-2.5 h-3 w-full overflow-hidden rounded-full bg-slate-200 dark:bg-slate-800">
            <div
              class="h-full rounded-full transition-all duration-500"
              :class="usedPct >= 85 ? 'bg-rose-500' : usedPct >= 70 ? 'bg-amber-500' : 'bg-indigo-600'"
              :style="{ width: `${usedPct}%` }"
            />
          </div>
        </div>

        <!-- 3 Core Safety Pillars -->
        <div class="mt-6 grid grid-cols-1 md:grid-cols-3 gap-4">
          <div class="rounded-xl border border-slate-100 bg-slate-50/50 p-4 dark:border-slate-800/80 dark:bg-slate-950/40">
            <div class="flex h-8 w-8 items-center justify-center rounded-lg bg-sky-100 text-sky-700 dark:bg-sky-500/15 dark:text-sky-300">
              <HardDrive class="h-4 w-4" />
            </div>
            <h3 class="mt-3 text-sm font-semibold text-slate-900 dark:text-white">
              {{ t("dashboard.feature1Title") }}
            </h3>
            <p class="mt-1 text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
              {{ t("dashboard.feature1Desc") }}
            </p>
          </div>
          <div class="rounded-xl border border-slate-100 bg-slate-50/50 p-4 dark:border-slate-800/80 dark:bg-slate-950/40">
            <div class="flex h-8 w-8 items-center justify-center rounded-lg bg-emerald-100 text-emerald-700 dark:bg-emerald-500/15 dark:text-emerald-300">
              <ShieldCheck class="h-4 w-4" />
            </div>
            <h3 class="mt-3 text-sm font-semibold text-slate-900 dark:text-white">
              {{ t("dashboard.feature2Title") }}
            </h3>
            <p class="mt-1 text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
              {{ t("dashboard.feature2Desc") }}
            </p>
          </div>
          <div class="rounded-xl border border-slate-100 bg-slate-50/50 p-4 dark:border-slate-800/80 dark:bg-slate-950/40">
            <div class="flex h-8 w-8 items-center justify-center rounded-lg bg-amber-100 text-amber-700 dark:bg-amber-500/15 dark:text-amber-300">
              <Sparkles class="h-4 w-4" />
            </div>
            <h3 class="mt-3 text-sm font-semibold text-slate-900 dark:text-white">
              {{ t("dashboard.feature3Title") }}
            </h3>
            <p class="mt-1 text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
              {{ t("dashboard.feature3Desc") }}
            </p>
          </div>
        </div>
      </div>
    </template>

    <!-- State 3: Full Diagnostic Overview after scan -->
    <template v-else>
      <!-- One-sentence smart diagnosis hero banner -->
      <div class="rounded-2xl border border-indigo-200/80 bg-gradient-to-r from-indigo-600 to-sky-600 p-6 text-white shadow-sm">
        <div class="flex flex-col md:flex-row md:items-center md:justify-between gap-4">
          <div class="space-y-1.5">
            <div class="inline-flex items-center gap-1.5 rounded-full bg-white/15 px-2.5 py-0.5 text-[11px] font-medium">
              <Sparkles class="h-3.5 w-3.5" />
              {{ t("dashboard.diagnosisBadge") }} · {{ store.scanSummary.targetRoot }}
            </div>
            <p class="text-base sm:text-lg font-semibold leading-snug">
              {{ headline }}
            </p>
          </div>

          <button
            v-if="isSystemScan"
            type="button"
            @click="store.navigateToCleanup('safe')"
            class="inline-flex shrink-0 items-center gap-2 rounded-xl bg-white px-4 py-2.5 text-xs font-bold text-indigo-700 shadow-xs hover:bg-indigo-50 transition-colors cursor-pointer"
          >
            {{ t("actions.viewCleanup") }}
            <ArrowRight class="h-4 w-4" />
          </button>
          <button
            v-else
            type="button"
            @click="store.navigateToInsights()"
            class="inline-flex shrink-0 items-center gap-2 rounded-xl bg-white px-4 py-2.5 text-xs font-bold text-indigo-700 shadow-xs hover:bg-indigo-50 transition-colors cursor-pointer"
          >
            <FolderSearch class="h-4 w-4" />
            {{ t("actions.viewInsights") }}
            <ArrowRight class="h-4 w-4" />
          </button>
        </div>
      </div>

      <!-- C: Personal Shell Folders Alert Banner (Desktop / Downloads / Documents >= 1 GB on C:) -->
      <div
        v-if="isSystemScan && store.personalFolderAlerts.length > 0"
        class="rounded-2xl border border-amber-200/90 bg-amber-50/80 p-4 dark:border-amber-900/60 dark:bg-amber-950/30"
      >
        <div class="flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3">
          <div class="flex items-start gap-3">
            <AlertTriangle class="h-5 w-5 text-amber-600 dark:text-amber-400 shrink-0 mt-0.5" />
            <div class="space-y-1">
              <div class="text-xs font-bold text-amber-900 dark:text-amber-200">
                {{ t("dashboard.personalAlertTitle") }}
              </div>
              <div class="flex flex-wrap gap-1.5">
                <span
                  v-for="pf in store.personalFolderAlerts"
                  :key="pf.id"
                  class="rounded-full bg-white/90 px-2.5 py-0.5 text-[11px] font-semibold text-amber-800 border border-amber-200/80 dark:bg-slate-900 dark:text-amber-300 dark:border-amber-800"
                >
                  {{ locale === "en-US" ? pf.labelEn : pf.labelZh }} · {{ formatBytes(pf.physicalBytes) }}
                </span>
              </div>
              <p class="text-[11px] text-amber-800/90 dark:text-amber-300/90">
                {{ t("dashboard.personalAlertDesc") }}
              </p>
            </div>
          </div>

          <button
            type="button"
            @click="store.navigateToToolbox('personal')"
            class="inline-flex shrink-0 items-center gap-1.5 rounded-xl bg-amber-600 px-4 py-2 text-xs font-semibold text-white hover:bg-amber-700 cursor-pointer"
          >
            {{ t("actions.goPersonalMigrate") }}
            <ArrowRight class="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      <!-- 4 Safety Tier KPI Cards -->
      <div class="grid grid-cols-2 lg:grid-cols-4 gap-4">
        <button
          type="button"
          @click="store.navigateToCleanup('safe')"
          class="group text-left rounded-xl border border-emerald-200/80 bg-white p-4 shadow-xs hover:border-emerald-400 transition-all dark:border-emerald-900/60 dark:bg-slate-900 cursor-pointer"
        >
          <div class="flex items-center justify-between">
            <span class="text-xs font-semibold text-emerald-700 dark:text-emerald-400">
              {{ t("tiers.safeShort") }}
            </span>
            <span class="rounded-full bg-emerald-50 px-2 py-0.5 text-[11px] font-medium text-emerald-700 dark:bg-emerald-500/15 dark:text-emerald-300">
              {{ store.diagnostics.tierTotals.safeCount }}
            </span>
          </div>
          <div class="mt-2 text-2xl font-bold tabular-nums text-slate-900 dark:text-white">
            {{ formatBytes(store.diagnostics.tierTotals.safeBytes) }}
          </div>
          <p class="mt-1 text-[11px] text-slate-500 dark:text-slate-400 line-clamp-2">
            {{ t("tiers.safeHint") }}
          </p>
        </button>

        <button
          type="button"
          @click="store.navigateToCleanup('rebuildable')"
          class="group text-left rounded-xl border border-amber-200/80 bg-white p-4 shadow-xs hover:border-amber-400 transition-all dark:border-amber-900/60 dark:bg-slate-900 cursor-pointer"
        >
          <div class="flex items-center justify-between">
            <span class="text-xs font-semibold text-amber-700 dark:text-amber-400">
              {{ t("tiers.rebuildableShort") }}
            </span>
            <span class="rounded-full bg-amber-50 px-2 py-0.5 text-[11px] font-medium text-amber-700 dark:bg-amber-500/15 dark:text-amber-300">
              {{ store.diagnostics.tierTotals.rebuildableCount }}
            </span>
          </div>
          <div class="mt-2 text-2xl font-bold tabular-nums text-slate-900 dark:text-white">
            {{ formatBytes(store.diagnostics.tierTotals.rebuildableBytes) }}
          </div>
          <p class="mt-1 text-[11px] text-slate-500 dark:text-slate-400 line-clamp-2">
            {{ t("tiers.rebuildableHint") }}
          </p>
        </button>

        <button
          type="button"
          @click="store.navigateToCleanup('guided')"
          class="group text-left rounded-xl border border-orange-200/80 bg-white p-4 shadow-xs hover:border-orange-400 transition-all dark:border-orange-900/60 dark:bg-slate-900 cursor-pointer"
        >
          <div class="flex items-center justify-between">
            <span class="text-xs font-semibold text-orange-700 dark:text-orange-400">
              {{ t("tiers.guidedShort") }}
            </span>
            <span class="rounded-full bg-orange-50 px-2 py-0.5 text-[11px] font-medium text-orange-700 dark:bg-orange-500/15 dark:text-orange-300">
              {{ store.diagnostics.tierTotals.guidedCount }}
            </span>
          </div>
          <div class="mt-2 text-2xl font-bold tabular-nums text-slate-900 dark:text-white">
            {{ formatBytes(store.diagnostics.tierTotals.guidedBytes) }}
          </div>
          <p class="mt-1 text-[11px] text-slate-500 dark:text-slate-400 line-clamp-2">
            {{ t("tiers.guidedHint") }}
          </p>
        </button>

        <button
          type="button"
          @click="store.navigateToCleanup('protected')"
          class="group text-left rounded-xl border border-rose-200/80 bg-white p-4 shadow-xs hover:border-rose-400 transition-all dark:border-rose-900/60 dark:bg-slate-900 cursor-pointer"
        >
          <div class="flex items-center justify-between">
            <span class="text-xs font-semibold text-rose-700 dark:text-rose-400">
              {{ t("tiers.protectedShort") }}
            </span>
            <span class="rounded-full bg-rose-50 px-2 py-0.5 text-[11px] font-medium text-rose-700 dark:bg-rose-500/15 dark:text-rose-300">
              {{ store.diagnostics.tierTotals.protectedCount }}
            </span>
          </div>
          <div class="mt-2 text-2xl font-bold tabular-nums text-slate-900 dark:text-white">
            {{ formatBytes(store.diagnostics.tierTotals.protectedBytes) }}
          </div>
          <p class="mt-1 text-[11px] text-slate-500 dark:text-slate-400 line-clamp-2">
            {{ t("tiers.protectedHint") }}
          </p>
        </button>
      </div>

      <!-- Two-column details: Top Directories + Transparent Reconciliation -->
      <div class="grid grid-cols-1 lg:grid-cols-12 gap-5">
        <!-- Top-level directories breakdown -->
        <div class="lg:col-span-7 rounded-2xl border border-slate-200/90 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900">
          <div class="flex items-center justify-between mb-4">
            <h3 class="text-sm font-semibold text-slate-900 dark:text-white">
              {{ t("dashboard.topDirsTitle") }}
            </h3>
            <span class="text-xs text-slate-400 tabular-nums">
              {{ t("dashboard.filesUnit", { count: formatCount(store.scanSummary.scannedFiles) }) }}
            </span>
          </div>

          <div class="space-y-3">
            <div
              v-for="(dir, idx) in topDirs"
              :key="dir.path"
              class="group"
            >
              <div class="flex items-center justify-between text-xs mb-1">
                <div class="flex items-center gap-2 min-w-0">
                  <span
                    class="h-2.5 w-2.5 rounded-xs shrink-0"
                    :class="dirBarColors[idx % dirBarColors.length]"
                  />
                  <span class="font-medium text-slate-800 dark:text-slate-200 truncate">
                    {{ dir.name }}
                  </span>
                  <span
                    v-if="insightByPath.get(dir.path.toLowerCase())"
                    class="shrink-0 rounded-full bg-indigo-50 px-2 py-0.2 text-[10px] font-medium text-indigo-700 dark:bg-indigo-500/15 dark:text-indigo-300"
                  >
                    {{
                      locale === "en-US"
                        ? insightByPath.get(dir.path.toLowerCase())!.tagEn
                        : insightByPath.get(dir.path.toLowerCase())!.tagZh
                    }}
                  </span>
                  <span class="text-[11px] text-slate-400 tabular-nums hidden sm:inline">
                    ({{ formatCount(dir.fileCount) }})
                  </span>
                </div>
                <div class="flex items-center gap-1.5 shrink-0">
                  <span class="font-semibold tabular-nums text-slate-900 dark:text-slate-100">
                    {{ formatBytes(dir.physicalBytes) }}
                  </span>
                  <button
                    v-if="dir.name !== '(Root Files)' && dir.dirCount > 0"
                    type="button"
                    @click="store.navigateToInsights(dir.path)"
                    class="opacity-0 group-hover:opacity-100 rounded p-0.5 text-slate-400 hover:text-indigo-600 transition-opacity cursor-pointer"
                    :title="t('insights.drillDown')"
                  >
                    <FolderSearch class="h-3.5 w-3.5" />
                  </button>
                  <button
                    v-if="dir.name !== '(Root Files)'"
                    type="button"
                    @click="store.openPath(dir.path)"
                    class="opacity-0 group-hover:opacity-100 rounded p-0.5 text-slate-400 hover:text-indigo-600 transition-opacity cursor-pointer"
                    :title="t('actions.openFolder')"
                  >
                    <FolderOpen class="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
              <div class="h-2 w-full overflow-hidden rounded-full bg-slate-100 dark:bg-slate-800">
                <div
                  class="h-full rounded-full transition-all duration-500"
                  :class="dirBarColors[idx % dirBarColors.length]"
                  :style="{
                    width: `${Math.max(2, Math.round((dir.physicalBytes / maxTopDirBytes) * 100))}%`,
                  }"
                />
              </div>
            </div>
          </div>
        </div>

        <!-- Drive Space Reconciliation & Safety Stats -->
        <div class="lg:col-span-5 rounded-2xl border border-slate-200/90 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900 flex flex-col justify-between">
          <div>
            <h3 class="text-sm font-semibold text-slate-900 dark:text-white mb-4">
              {{ t("dashboard.reconcileTitle") }}
            </h3>

            <div class="space-y-2.5 text-xs">
              <div class="flex items-center justify-between py-1.5 border-b border-slate-100 dark:border-slate-800">
                <span class="text-slate-500 dark:text-slate-400">{{ t("dashboard.volumeUsed") }}</span>
                <span class="font-bold tabular-nums text-slate-900 dark:text-white">
                  {{ formatBytes(store.scanSummary.volumeUsedBytes) }}
                </span>
              </div>
              <div class="flex items-center justify-between py-1.5 border-b border-slate-100 dark:border-slate-800">
                <span class="text-slate-500 dark:text-slate-400">{{ t("dashboard.scannedLocal") }}</span>
                <span class="font-semibold tabular-nums text-indigo-600 dark:text-indigo-400">
                  {{ formatBytes(store.scanSummary.scannedPhysicalBytes) }}
                </span>
              </div>
              <div class="flex items-center justify-between py-1.5 border-b border-slate-100 dark:border-slate-800">
                <span class="text-slate-500 dark:text-slate-400">{{ t("dashboard.unscannedGap") }}</span>
                <span class="font-semibold tabular-nums text-amber-700 dark:text-amber-400">
                  {{ formatBytes(store.scanSummary.unscannedGapBytes) }}
                </span>
              </div>
              <div class="flex items-center justify-between py-1.5 border-b border-slate-100 dark:border-slate-800">
                <span class="inline-flex items-center gap-1.5 text-slate-500 dark:text-slate-400">
                  <Link2 class="h-3.5 w-3.5 text-emerald-500" />
                  {{ t("dashboard.skippedReparse") }}
                </span>
                <span class="font-medium tabular-nums text-slate-700 dark:text-slate-300">
                  {{ formatCount(store.scanSummary.skippedReparsePoints) }}
                </span>
              </div>
              <div class="flex items-center justify-between py-1.5 border-b border-slate-100 dark:border-slate-800">
                <span class="inline-flex items-center gap-1.5 text-slate-500 dark:text-slate-400">
                  <Cloud class="h-3.5 w-3.5 text-sky-500" />
                  {{ t("dashboard.cloudPlaceholders") }}
                </span>
                <span class="font-medium tabular-nums text-slate-700 dark:text-slate-300">
                  {{ formatCount(store.scanSummary.cloudPlaceholderFiles) }}
                  <span v-if="store.scanSummary.cloudPlaceholderBytes > 0" class="text-slate-400">
                    ({{ formatBytes(store.scanSummary.cloudPlaceholderBytes) }})
                  </span>
                </span>
              </div>
              <div class="flex items-center justify-between py-1.5 border-b border-slate-100 dark:border-slate-800">
                <span class="inline-flex items-center gap-1.5 text-slate-500 dark:text-slate-400">
                  <ShieldAlert class="h-3.5 w-3.5 text-slate-400" />
                  {{ t("dashboard.accessDeniedDirs") }}
                </span>
                <span class="font-medium tabular-nums text-slate-700 dark:text-slate-300">
                  {{ formatCount(store.scanSummary.accessDeniedDirs) }}
                </span>
              </div>
              <div class="flex items-center justify-between py-1.5">
                <span class="text-slate-500 dark:text-slate-400">{{ t("dashboard.scanDuration") }}</span>
                <span class="font-medium tabular-nums text-slate-700 dark:text-slate-300">
                  {{ formatDuration(store.scanSummary.durationMs) }}
                </span>
              </div>
            </div>
          </div>

          <div class="mt-4 flex items-start gap-2 rounded-xl bg-slate-50 p-3 text-[11px] text-slate-500 dark:bg-slate-950/60 dark:text-slate-400 leading-relaxed">
            <Info class="h-3.5 w-3.5 shrink-0 mt-0.5 text-slate-400" />
            <span>{{ t("dashboard.unscannedGapHint") }}</span>
          </div>
        </div>
      </div>
    </template>
  </div>
</template>
