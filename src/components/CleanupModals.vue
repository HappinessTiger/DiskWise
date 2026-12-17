<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  Loader2,
  ShieldCheck,
  Trash2,
  X,
} from "@lucide/vue";
import { useDiskWiseStore } from "@/stores/diskwiseStore";
import { formatBytes, formatCount, formatDuration, getRuleCopy } from "@/utils/format";

const store = useDiskWiseStore();
const { t, locale } = useI18n();

const modeLabel = computed(() =>
  store.deleteMode === "permanent"
    ? t("cleanup.modePermanent")
    : t("cleanup.modeRecycle")
);

const progressPct = computed(() => {
  const p = store.cleanupProgress;
  if (!p) return 5;
  return Math.max(2, Math.min(99, p.percent));
});

const currentRuleDisplayName = computed(() => {
  const p = store.cleanupProgress;
  if (!p) return "";
  return locale.value === "en-US" ? p.currentRuleNameEn : p.currentRuleNameZh;
});
</script>

<template>
  <!-- 1. Secondary Confirmation Modal -->
  <div
    v-if="store.showConfirmModal"
    class="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4"
  >
    <div
      class="w-full max-w-lg rounded-2xl border border-slate-200 bg-white shadow-2xl dark:border-slate-800 dark:bg-slate-900 overflow-hidden"
    >
      <div class="flex items-center justify-between border-b border-slate-100 px-5 py-4 dark:border-slate-800">
        <div class="flex items-center gap-2">
          <ShieldCheck class="h-5 w-5 text-emerald-600 dark:text-emerald-400" />
          <h3 class="text-base font-semibold text-slate-900 dark:text-white">
            {{ t("cleanup.confirmTitle") }}
          </h3>
        </div>
        <button
          type="button"
          @click="store.showConfirmModal = false"
          class="rounded-lg p-1 text-slate-400 hover:bg-slate-100 hover:text-slate-600 dark:hover:bg-slate-800 cursor-pointer"
        >
          <X class="h-4 w-4" />
        </button>
      </div>

      <div class="p-5 space-y-4">
        <p class="text-xs text-slate-600 dark:text-slate-300 leading-relaxed">
          {{
            t("cleanup.confirmDesc", {
              mode: modeLabel,
              count: store.selectedRules.length,
              size: formatBytes(store.selectedTotalBytes),
            })
          }}
        </p>

        <div
          v-if="store.selectedRebuildableCount > 0"
          class="flex items-start gap-2 rounded-lg bg-amber-50 p-3 text-xs text-amber-800 dark:bg-amber-950/40 dark:text-amber-200"
        >
          <AlertTriangle class="h-4 w-4 shrink-0 mt-0.5" />
          <span>
            {{
              t("cleanup.confirmRebuildWarn", {
                count: store.selectedRebuildableCount,
              })
            }}
          </span>
        </div>

        <div class="max-h-56 overflow-y-auto rounded-xl border border-slate-100 divide-y divide-slate-100 dark:border-slate-800 dark:divide-slate-800">
          <div
            v-for="r in store.selectedRules"
            :key="r.id"
            class="flex items-center justify-between gap-3 px-3.5 py-2.5 text-xs"
          >
            <div class="flex items-center gap-2 min-w-0">
              <span
                class="h-2 w-2 rounded-full shrink-0"
                :class="r.tier === 'safe' ? 'bg-emerald-500' : 'bg-amber-500'"
              />
              <span class="truncate font-medium text-slate-800 dark:text-slate-200">
                {{ getRuleCopy(r, locale).name }}
              </span>
            </div>
            <span class="font-semibold tabular-nums text-slate-700 dark:text-slate-300 shrink-0">
              {{ formatBytes(r.totalPhysicalBytes) }}
            </span>
          </div>
        </div>
      </div>

      <div class="flex items-center justify-end gap-2.5 border-t border-slate-100 bg-slate-50/70 px-5 py-3.5 dark:border-slate-800 dark:bg-slate-900/50">
        <button
          type="button"
          @click="store.showConfirmModal = false"
          class="rounded-lg border border-slate-200 bg-white px-4 py-2 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
        >
          {{ t("actions.cancel") }}
        </button>
        <button
          type="button"
          @click="store.executeSelectedCleanup()"
          class="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-4 py-2 text-xs font-semibold text-white hover:bg-emerald-700 shadow-xs cursor-pointer"
        >
          <Trash2 class="h-3.5 w-3.5" />
          {{ t("actions.confirmClean") }}
        </button>
      </div>
    </div>
  </div>

  <!-- 2. Real-time Cleaning Progress Modal -->
  <div
    v-if="store.isCleaning"
    class="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4"
  >
    <div
      class="w-full max-w-md rounded-2xl border border-slate-200 bg-white p-6 shadow-2xl dark:border-slate-800 dark:bg-slate-900"
    >
      <div class="flex items-center gap-3">
        <Loader2 class="h-5 w-5 animate-spin text-emerald-600" />
        <h3 class="text-base font-semibold text-slate-900 dark:text-white">
          {{ t("cleanup.cleaningTitle") }}
        </h3>
      </div>

      <div class="mt-4">
        <div class="h-2.5 w-full overflow-hidden rounded-full bg-slate-100 dark:bg-slate-800">
          <div
            class="h-full rounded-full bg-emerald-500 transition-all duration-300"
            :style="{ width: `${progressPct}%` }"
          />
        </div>
        <div
          v-if="store.cleanupProgress"
          class="mt-3 space-y-1.5 text-xs text-slate-600 dark:text-slate-300"
        >
          <div class="flex items-center justify-between gap-2">
            <span class="truncate font-medium">
              {{
                store.cleanupProgress.phase === "finalizing"
                  ? t("cleanup.cleaningFinalizing")
                  : t("cleanup.cleaningStep", {
                      current: store.cleanupProgress.currentIndex,
                      total: store.cleanupProgress.totalRules,
                      name: currentRuleDisplayName,
                    })
              }}
            </span>
            <span class="shrink-0 font-bold tabular-nums text-emerald-600 dark:text-emerald-400">
              {{ progressPct }}%
            </span>
          </div>
          <div class="flex items-center justify-between text-slate-500 dark:text-slate-400 tabular-nums">
            <span>{{ formatBytes(store.cleanupProgress.freedBytesSoFar) }}</span>
            <span>{{ t("dashboard.filesUnit", { count: formatCount(store.cleanupProgress.deletedFilesSoFar) }) }}</span>
          </div>
        </div>
      </div>
    </div>
  </div>

  <!-- 3. Cleanup Result & Before/After Audit Report Modal -->
  <div
    v-if="store.showResultModal && store.lastCleanupReport"
    class="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4"
  >
    <div
      class="w-full max-w-xl rounded-2xl border border-slate-200 bg-white shadow-2xl dark:border-slate-800 dark:bg-slate-900 overflow-hidden"
    >
      <div class="flex items-center justify-between border-b border-slate-100 px-5 py-4 dark:border-slate-800">
        <div class="flex items-center gap-2">
          <CheckCircle2 class="h-5 w-5 text-emerald-600 dark:text-emerald-400" />
          <h3 class="text-base font-semibold text-slate-900 dark:text-white">
            {{ t("cleanup.resultTitle") }}
          </h3>
        </div>
        <button
          type="button"
          @click="store.showResultModal = false"
          class="rounded-lg p-1 text-slate-400 hover:bg-slate-100 dark:hover:bg-slate-800 cursor-pointer"
        >
          <X class="h-4 w-4" />
        </button>
      </div>

      <div class="p-5 space-y-4">
        <!-- Before / After Space Comparison Banner -->
        <div class="grid grid-cols-3 gap-3 rounded-xl bg-emerald-50/70 p-4 dark:bg-emerald-950/30 border border-emerald-200/70 dark:border-emerald-900/50">
          <div>
            <div class="text-[11px] text-slate-500 dark:text-slate-400">
              {{ t("cleanup.beforeFree") }}
            </div>
            <div class="mt-0.5 text-base font-bold tabular-nums text-slate-800 dark:text-slate-100">
              {{ formatBytes(store.lastCleanupReport.beforeFreeBytes) }}
            </div>
          </div>
          <div class="flex flex-col items-center justify-center">
            <ArrowRight class="h-4 w-4 text-emerald-600 dark:text-emerald-400" />
            <div class="mt-0.5 text-sm font-bold tabular-nums text-emerald-700 dark:text-emerald-300">
              +{{ formatBytes(store.lastCleanupReport.totalFreedBytes) }}
            </div>
          </div>
          <div class="text-right">
            <div class="text-[11px] text-slate-500 dark:text-slate-400">
              {{ t("cleanup.afterFree") }}
            </div>
            <div class="mt-0.5 text-base font-bold tabular-nums text-emerald-700 dark:text-emerald-300">
              {{ formatBytes(store.lastCleanupReport.afterFreeBytes) }}
            </div>
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2 text-xs text-slate-500 dark:text-slate-400">
          <span>
            {{ t("cleanup.deletedFiles") }}：
            <strong class="text-slate-800 dark:text-slate-200 tabular-nums">
              {{ formatCount(store.lastCleanupReport.totalDeletedFiles) }}
            </strong>
            · {{ formatDuration(store.lastCleanupReport.durationMs) }}
          </span>
          <span>
            {{
              t("cleanup.skippedSummary", {
                hot: store.lastCleanupReport.totalSkippedHot,
                locked: store.lastCleanupReport.totalSkippedLocked,
                reparse: store.lastCleanupReport.totalSkippedReparse,
              })
            }}
          </span>
        </div>

        <!-- Per-rule breakdown -->
        <div class="max-h-56 overflow-y-auto rounded-xl border border-slate-100 divide-y divide-slate-100 dark:border-slate-800 dark:divide-slate-800">
          <div
            v-for="item in store.lastCleanupReport.items"
            :key="item.ruleId"
            class="flex items-center justify-between gap-3 px-3.5 py-2.5 text-xs"
          >
            <div class="min-w-0">
              <div class="font-medium text-slate-800 dark:text-slate-200 truncate">
                {{ locale === "en-US" ? item.ruleNameEn : item.ruleNameZh }}
              </div>
              <div
                v-if="item.blockedReason"
                class="text-[11px] text-rose-600 dark:text-rose-400"
              >
                {{ t("cleanup.itemBlocked", { reason: item.blockedReason }) }}
              </div>
              <div v-else class="text-[11px] text-slate-400 tabular-nums">
                {{ t("dashboard.filesUnit", { count: formatCount(item.deletedFiles) }) }}
                <template v-if="item.skippedHotFiles > 0">
                  · hot: {{ item.skippedHotFiles }}
                </template>
                <template v-if="item.skippedLockedFiles > 0">
                  · locked: {{ item.skippedLockedFiles }}
                </template>
                <div
                  v-if="item.lockingProcesses && item.lockingProcesses.length > 0"
                  class="mt-0.5 text-amber-600 dark:text-amber-400"
                >
                  {{ t("cleanup.lockedByProcesses", { procs: item.lockingProcesses.join(", ") }) }}
                </div>
              </div>
            </div>
            <div class="font-semibold tabular-nums text-emerald-700 dark:text-emerald-400 shrink-0">
              {{ formatBytes(item.freedBytes) }}
            </div>
          </div>
        </div>
      </div>

      <div class="flex justify-end border-t border-slate-100 bg-slate-50/70 px-5 py-3.5 dark:border-slate-800 dark:bg-slate-900/50">
        <button
          type="button"
          @click="store.showResultModal = false"
          class="rounded-lg bg-slate-900 px-4 py-2 text-xs font-semibold text-white hover:bg-slate-800 dark:bg-indigo-600 dark:hover:bg-indigo-500 cursor-pointer"
        >
          {{ t("actions.close") }}
        </button>
      </div>
    </div>
  </div>
</template>
