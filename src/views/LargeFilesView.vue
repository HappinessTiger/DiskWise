<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { FolderOpen, Play, Radar, Search, Sparkles } from "@lucide/vue";
import { useDiskWiseStore } from "@/stores/diskwiseStore";
import type { LargeFileCategory } from "@/types/diskwise";
import { formatBytes, formatUnixDate } from "@/utils/format";

const store = useDiskWiseStore();
const { t } = useI18n();

const categoryFilter = ref<LargeFileCategory | "all">("all");
const minThresholdMb = ref<number>(500);
const searchQuery = ref<string>("");

const categories: Array<LargeFileCategory | "all"> = [
  "all",
  "installer",
  "disk_image",
  "archive",
  "video",
  "virtual_disk",
  "ai_model",
  "other",
];

const thresholds = [100, 500, 1024];

const filteredFiles = computed(() => {
  const list = store.scanSummary?.largeFiles ?? [];
  const minBytes = minThresholdMb.value * 1024 * 1024;
  const q = searchQuery.value.trim().toLowerCase();

  return list.filter((f) => {
    if (f.physicalBytes < minBytes) return false;
    if (categoryFilter.value !== "all" && f.category !== categoryFilter.value) {
      return false;
    }
    if (
      q &&
      !f.name.toLowerCase().includes(q) &&
      !f.path.toLowerCase().includes(q)
    ) {
      return false;
    }
    return true;
  });
});

function categoryBadgeClass(cat: LargeFileCategory): string {
  switch (cat) {
    case "virtual_disk":
      return "bg-violet-50 text-violet-700 dark:bg-violet-500/15 dark:text-violet-300";
    case "ai_model":
      return "bg-fuchsia-50 text-fuchsia-700 dark:bg-fuchsia-500/15 dark:text-fuchsia-300";
    case "video":
      return "bg-sky-50 text-sky-700 dark:bg-sky-500/15 dark:text-sky-300";
    case "installer":
      return "bg-amber-50 text-amber-700 dark:bg-amber-500/15 dark:text-amber-300";
    case "disk_image":
      return "bg-rose-50 text-rose-700 dark:bg-rose-500/15 dark:text-rose-300";
    case "archive":
      return "bg-teal-50 text-teal-700 dark:bg-teal-500/15 dark:text-teal-300";
    default:
      return "bg-slate-100 text-slate-600 dark:bg-slate-800 dark:text-slate-300";
  }
}
</script>

<template>
  <div class="space-y-4 pb-8">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="text-lg font-bold text-slate-900 dark:text-white">
          {{ t("radar.title") }}
        </h2>
        <p class="text-xs text-slate-500 dark:text-slate-400">
          {{ t("radar.subtitle") }}
        </p>
      </div>

      <div v-if="store.scanSummary" class="flex items-center gap-2 text-xs">
        <span class="text-slate-500 dark:text-slate-400">{{ t("radar.thresholdLabel") }}</span>
        <div class="inline-flex rounded-lg border border-slate-200 bg-white p-0.5 dark:border-slate-800 dark:bg-slate-900">
          <button
            v-for="mb in thresholds"
            :key="mb"
            type="button"
            @click="minThresholdMb = mb"
            class="rounded-md px-2.5 py-1 text-xs font-medium transition-colors cursor-pointer"
            :class="
              minThresholdMb === mb
                ? 'bg-indigo-600 text-white'
                : 'text-slate-600 hover:text-slate-900 dark:text-slate-400 dark:hover:text-white'
            "
          >
            {{ mb >= 1024 ? "≥ 1 GB" : `≥ ${mb} MB` }}
          </button>
        </div>
      </div>
    </div>

    <!-- Empty pre-scan state -->
    <div
      v-if="!store.scanSummary"
      class="flex flex-col items-center justify-center rounded-2xl border border-dashed border-slate-300 bg-white/80 py-20 px-6 text-center dark:border-slate-800 dark:bg-slate-900/60"
    >
      <div class="flex h-12 w-12 items-center justify-center rounded-2xl bg-indigo-50 text-indigo-600 dark:bg-indigo-500/15 dark:text-indigo-400">
        <Radar class="h-6 w-6" />
      </div>
      <h3 class="mt-4 text-base font-semibold text-slate-900 dark:text-white">
        {{ t("cleanup.emptyTitle") }}
      </h3>
      <button
        type="button"
        @click="store.startScan()"
        class="mt-4 inline-flex items-center gap-2 rounded-xl bg-indigo-600 px-5 py-2.5 text-xs font-semibold text-white hover:bg-indigo-700 cursor-pointer"
      >
        <Play class="h-3.5 w-3.5 fill-current" />
        {{ t("actions.startScan") }}
      </button>
    </div>

    <template v-else>
      <!-- Filter bar -->
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex flex-wrap items-center gap-1.5">
          <button
            v-for="cat in categories"
            :key="cat"
            type="button"
            @click="categoryFilter = cat"
            class="rounded-full px-3 py-1 text-xs font-medium transition-colors cursor-pointer"
            :class="
              categoryFilter === cat
                ? 'bg-slate-900 text-white dark:bg-indigo-600'
                : 'bg-white border border-slate-200 text-slate-600 hover:bg-slate-50 dark:bg-slate-900 dark:border-slate-800 dark:text-slate-300'
            "
          >
            {{ t(`radar.cat_${cat}`) }}
          </button>
        </div>

        <div class="relative w-full sm:w-64">
          <Search class="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-slate-400" />
          <input
            v-model="searchQuery"
            type="text"
            :placeholder="t('radar.searchPlaceholder')"
            class="w-full rounded-xl border border-slate-200 bg-white pl-9 pr-3 py-1.5 text-xs text-slate-800 outline-none focus:border-indigo-500 dark:border-slate-800 dark:bg-slate-900 dark:text-slate-100"
          />
        </div>
      </div>

      <!-- Large files table -->
      <div class="overflow-hidden rounded-2xl border border-slate-200/90 bg-white shadow-xs dark:border-slate-800 dark:bg-slate-900">
        <div
          v-if="filteredFiles.length === 0"
          class="py-16 text-center text-xs text-slate-500 dark:text-slate-400"
        >
          {{ t("radar.empty") }}
        </div>

        <table v-else class="w-full text-left border-collapse">
          <thead>
            <tr class="border-b border-slate-100 bg-slate-50/80 text-[11px] font-semibold uppercase tracking-wider text-slate-500 dark:border-slate-800 dark:bg-slate-950/40 dark:text-slate-400">
              <th class="px-4 py-3">{{ t("radar.colFile") }}</th>
              <th class="px-3 py-3 w-28">{{ t("radar.colCategory") }}</th>
              <th class="px-3 py-3 w-36 text-right">{{ t("radar.colSize") }}</th>
              <th class="px-3 py-3 w-28 text-right">{{ t("radar.colModified") }}</th>
              <th class="px-4 py-3 w-56 text-right">{{ t("radar.colAction") }}</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-slate-100 text-xs dark:divide-slate-800/80">
            <tr
              v-for="file in filteredFiles"
              :key="file.path"
              class="hover:bg-slate-50/70 dark:hover:bg-slate-800/40 transition-colors"
            >
              <td class="px-4 py-3 max-w-md">
                <div class="font-semibold text-slate-900 dark:text-slate-100 truncate" :title="file.name">
                  {{ file.name }}
                </div>
                <div class="mt-0.5 font-mono text-[11px] text-slate-400 truncate" :title="file.parentDir">
                  {{ file.parentDir }}
                </div>
                <span
                  v-if="file.isSparseOrCompressed && file.logicalBytes > file.physicalBytes"
                  class="mt-1 inline-block rounded bg-sky-50 px-1.5 py-0.5 text-[10px] text-sky-700 dark:bg-sky-950/60 dark:text-sky-300"
                >
                  {{ t("radar.sparseBadge", { logical: formatBytes(file.logicalBytes) }) }}
                </span>
              </td>
              <td class="px-3 py-3">
                <span
                  class="inline-flex rounded-full px-2 py-0.5 text-[11px] font-medium"
                  :class="categoryBadgeClass(file.category)"
                >
                  {{ t(`radar.cat_${file.category}`) }}
                </span>
              </td>
              <td class="px-3 py-3 text-right font-bold tabular-nums text-slate-900 dark:text-white">
                {{ formatBytes(file.physicalBytes) }}
              </td>
              <td class="px-3 py-3 text-right tabular-nums text-slate-500 dark:text-slate-400">
                {{ formatUnixDate(file.modifiedUnixSecs) }}
              </td>
              <td class="px-4 py-3 text-right">
                <div class="inline-flex items-center justify-end gap-1">
                  <button
                    type="button"
                    @click="
                      store.openAiDiagnose({
                        path: file.path,
                        name: file.name,
                        knownBytes: file.physicalBytes,
                      })
                    "
                    class="inline-flex items-center gap-1 rounded-lg bg-violet-50 px-2.5 py-1.5 text-xs font-semibold text-violet-700 hover:bg-violet-100 dark:bg-violet-500/15 dark:text-violet-300 dark:hover:bg-violet-500/25 cursor-pointer"
                  >
                    <Sparkles class="h-3.5 w-3.5" />
                    {{ t("ai.diagnoseBtn") }}
                  </button>
                  <button
                    type="button"
                    @click="store.openPath(file.path)"
                    class="inline-flex items-center gap-1 rounded-lg px-2 py-1.5 text-xs font-medium text-indigo-600 hover:bg-indigo-50 dark:text-indigo-400 dark:hover:bg-indigo-950/50 cursor-pointer"
                  >
                    <FolderOpen class="h-3.5 w-3.5" />
                    {{ t("actions.locateFile") }}
                  </button>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </template>
  </div>
</template>
