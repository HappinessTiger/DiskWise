<script setup lang="ts">
import { onMounted } from "vue";
import { useI18n } from "vue-i18n";
import { ArrowRight, FolderOpen, History } from "@lucide/vue";
import { useDiskWiseStore } from "@/stores/diskwiseStore";
import {
  formatBytes,
  formatCount,
  formatDuration,
  formatIsoDateTime,
} from "@/utils/format";

const store = useDiskWiseStore();
const { t, locale } = useI18n();

onMounted(async () => {
  await store.loadAuditHistory();
  if (store.auditLogs.length > 0 && !store.selectedAuditDetail) {
    await store.selectAuditLog(store.auditLogs[0].reportId);
  }
});
</script>

<template>
  <div class="space-y-4 pb-8">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="text-lg font-bold text-slate-900 dark:text-white">
          {{ t("history.title") }}
        </h2>
        <p class="text-xs text-slate-500 dark:text-slate-400">
          {{ t("history.subtitle") }}
        </p>
      </div>

      <button
        v-if="store.runtimeInfo.auditLogDir"
        type="button"
        @click="store.openPath(store.runtimeInfo.auditLogDir)"
        class="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3.5 py-2 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-800 dark:bg-slate-900 dark:text-slate-200 cursor-pointer"
      >
        <FolderOpen class="h-3.5 w-3.5 text-indigo-500" />
        {{ t("actions.openLogDir") }}
      </button>
    </div>

    <div
      v-if="store.auditLogs.length === 0"
      class="flex flex-col items-center justify-center rounded-2xl border border-dashed border-slate-300 bg-white/80 py-20 px-6 text-center dark:border-slate-800 dark:bg-slate-900/60"
    >
      <History class="h-10 w-10 text-slate-300 dark:text-slate-600" />
      <p class="mt-3 text-xs text-slate-500 dark:text-slate-400">
        {{ t("history.empty") }}
      </p>
    </div>

    <div v-else class="grid grid-cols-1 lg:grid-cols-12 gap-5">
      <!-- Left session list -->
      <div class="lg:col-span-4 space-y-2">
        <button
          v-for="log in store.auditLogs"
          :key="log.reportId"
          type="button"
          @click="store.selectAuditLog(log.reportId)"
          class="w-full text-left rounded-xl border p-3.5 transition-all cursor-pointer"
          :class="
            store.selectedAuditDetail?.reportId === log.reportId
              ? 'border-indigo-400 bg-indigo-50/60 dark:border-indigo-500/60 dark:bg-indigo-950/30'
              : 'border-slate-200 bg-white hover:border-slate-300 dark:border-slate-800 dark:bg-slate-900'
          "
        >
          <div class="flex items-center justify-between text-xs">
            <span class="font-semibold text-slate-900 dark:text-white">
              {{ log.targetRoot }}
            </span>
            <span class="font-bold tabular-nums text-emerald-600 dark:text-emerald-400">
              +{{ formatBytes(log.totalFreedBytes) }}
            </span>
          </div>
          <div class="mt-1 flex items-center justify-between text-[11px] text-slate-500 dark:text-slate-400">
            <span>{{ formatIsoDateTime(log.timestampUtc) }}</span>
            <span>{{ t("dashboard.filesUnit", { count: formatCount(log.totalDeletedFiles) }) }}</span>
          </div>
        </button>
      </div>

      <!-- Right audit detail -->
      <div class="lg:col-span-8 rounded-2xl border border-slate-200/90 bg-white p-5 shadow-xs dark:border-slate-800 dark:bg-slate-900">
        <div
          v-if="!store.selectedAuditDetail"
          class="py-16 text-center text-xs text-slate-400"
        >
          {{ t("history.selectPrompt") }}
        </div>

        <div v-else class="space-y-4">
          <div class="flex items-center justify-between text-xs text-slate-500 dark:text-slate-400">
            <span>{{ formatIsoDateTime(store.selectedAuditDetail.timestampUtc) }}</span>
            <span>
              {{ formatDuration(store.selectedAuditDetail.durationMs) }} ·
              {{
                store.selectedAuditDetail.mode === "permanent"
                  ? t("cleanup.modePermanent")
                  : t("cleanup.modeRecycle")
              }}
            </span>
          </div>

          <div class="grid grid-cols-3 gap-3 rounded-xl bg-slate-50 p-4 dark:bg-slate-950/60">
            <div>
              <div class="text-[11px] text-slate-500">{{ t("cleanup.beforeFree") }}</div>
              <div class="mt-0.5 text-base font-bold tabular-nums text-slate-800 dark:text-slate-100">
                {{ formatBytes(store.selectedAuditDetail.beforeFreeBytes) }}
              </div>
            </div>
            <div class="flex flex-col items-center justify-center">
              <ArrowRight class="h-4 w-4 text-emerald-500" />
              <div class="text-sm font-bold tabular-nums text-emerald-600 dark:text-emerald-400">
                +{{ formatBytes(store.selectedAuditDetail.totalFreedBytes) }}
              </div>
            </div>
            <div class="text-right">
              <div class="text-[11px] text-slate-500">{{ t("cleanup.afterFree") }}</div>
              <div class="mt-0.5 text-base font-bold tabular-nums text-emerald-700 dark:text-emerald-300">
                {{ formatBytes(store.selectedAuditDetail.afterFreeBytes) }}
              </div>
            </div>
          </div>

          <div class="text-xs text-slate-500 dark:text-slate-400">
            {{
              t("cleanup.skippedSummary", {
                hot: store.selectedAuditDetail.totalSkippedHot,
                locked: store.selectedAuditDetail.totalSkippedLocked,
                reparse: store.selectedAuditDetail.totalSkippedReparse,
              })
            }}
          </div>

          <div class="divide-y divide-slate-100 rounded-xl border border-slate-100 dark:divide-slate-800 dark:border-slate-800">
            <div
              v-for="item in store.selectedAuditDetail.items"
              :key="item.ruleId"
              class="flex items-center justify-between gap-3 px-4 py-3 text-xs"
            >
              <div class="min-w-0">
                <div class="font-medium text-slate-900 dark:text-slate-100 truncate">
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
                  <div
                    v-if="item.lockingProcesses && item.lockingProcesses.length > 0"
                    class="mt-0.5 text-amber-600 dark:text-amber-400"
                  >
                    {{ t("cleanup.lockedByProcesses", { procs: item.lockingProcesses.join(", ") }) }}
                  </div>
                </div>
              </div>
              <div class="font-bold tabular-nums text-emerald-600 dark:text-emerald-400 shrink-0">
                {{ formatBytes(item.freedBytes) }}
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
