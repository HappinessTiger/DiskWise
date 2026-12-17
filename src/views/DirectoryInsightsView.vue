<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import {
  ArrowLeft,
  ChevronRight,
  ExternalLink,
  FolderOpen,
  FolderSearch,
  Loader2,
  PackageX,
  Play,
  Search,
  Sparkles,
} from "@lucide/vue";
import { api } from "@/api/tauri";
import { useDiskWiseStore } from "@/stores/diskwiseStore";
import type { DirInsight, DirPurpose } from "@/types/diskwise";
import { formatBytes, formatCount } from "@/utils/format";

type PurposeGroup = "all" | "apps" | "games" | "dev" | "data" | "unknown";

interface BreadcrumbLevel {
  label: string;
  path: string;
  items: DirInsight[];
}

const store = useDiskWiseStore();
const { t, locale } = useI18n();

const stack = ref<BreadcrumbLevel[]>([]);
const loadingDrill = ref(false);
const filterGroup = ref<PurposeGroup>("all");
const searchQuery = ref("");

const currentLevel = computed<BreadcrumbLevel | null>(() => {
  if (stack.value.length > 0) {
    return stack.value[stack.value.length - 1];
  }
  if (store.scanSummary && store.dirInsights.length > 0) {
    return {
      label: store.scanSummary.targetRoot,
      path: store.scanSummary.targetRoot,
      items: store.dirInsights,
    };
  }
  return null;
});

function matchesGroup(purpose: DirPurpose, group: PurposeGroup): boolean {
  if (group === "all") return true;
  if (group === "apps") {
    return (
      purpose === "installed_app" ||
      purpose === "software_container" ||
      purpose === "portable_app"
    );
  }
  if (group === "games") return purpose === "game_library";
  if (group === "dev") {
    return (
      purpose === "dev_code" ||
      purpose === "dev_toolchain" ||
      purpose === "ai_models"
    );
  }
  if (group === "data") {
    return (
      purpose === "chat_data" ||
      purpose === "cloud_download" ||
      purpose === "media_creative" ||
      purpose === "personal_data" ||
      purpose === "backup_vm" ||
      purpose === "disk_wise_data"
    );
  }
  return purpose === "unknown" || purpose === "system_core";
}

const filteredItems = computed(() => {
  const items = currentLevel.value?.items ?? [];
  const q = searchQuery.value.trim().toLowerCase();
  return items.filter((item) => {
    if (!matchesGroup(item.purpose, filterGroup.value)) return false;
    if (q) {
      const hay = [
        item.name,
        item.tagZh,
        item.tagEn,
        item.descriptionZh,
        item.descriptionEn,
        item.matchedApp?.displayName ?? "",
        item.matchedApp?.publisher ?? "",
      ]
        .join(" ")
        .toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  });
});

const maxBytes = computed(() =>
  filteredItems.value.length > 0
    ? Math.max(filteredItems.value[0].physicalBytes, 1)
    : 1
);

function badgeClass(purpose: DirPurpose): string {
  switch (purpose) {
    case "installed_app":
      return "bg-indigo-50 text-indigo-700 ring-indigo-600/20 dark:bg-indigo-500/15 dark:text-indigo-300";
    case "software_container":
      return "bg-violet-50 text-violet-700 ring-violet-600/20 dark:bg-violet-500/15 dark:text-violet-300";
    case "portable_app":
      return "bg-sky-50 text-sky-700 ring-sky-600/20 dark:bg-sky-500/15 dark:text-sky-300";
    case "game_library":
      return "bg-fuchsia-50 text-fuchsia-700 ring-fuchsia-600/20 dark:bg-fuchsia-500/15 dark:text-fuchsia-300";
    case "dev_code":
    case "dev_toolchain":
      return "bg-teal-50 text-teal-700 ring-teal-600/20 dark:bg-teal-500/15 dark:text-teal-300";
    case "ai_models":
      return "bg-purple-50 text-purple-700 ring-purple-600/20 dark:bg-purple-500/15 dark:text-purple-300";
    case "chat_data":
    case "cloud_download":
    case "media_creative":
    case "personal_data":
    case "backup_vm":
      return "bg-amber-50 text-amber-800 ring-amber-600/20 dark:bg-amber-500/15 dark:text-amber-300";
    case "disk_wise_data":
      return "bg-emerald-50 text-emerald-700 ring-emerald-600/20 dark:bg-emerald-500/15 dark:text-emerald-300";
    case "system_core":
      return "bg-rose-50 text-rose-700 ring-rose-600/20 dark:bg-rose-500/15 dark:text-rose-300";
    default:
      return "bg-slate-100 text-slate-600 ring-slate-500/15 dark:bg-slate-800 dark:text-slate-300";
  }
}

function resetRootStack() {
  if (store.scanSummary) {
    stack.value = [
      {
        label: store.scanSummary.targetRoot,
        path: store.scanSummary.targetRoot,
        items: store.dirInsights,
      },
    ];
  } else {
    stack.value = [];
  }
}

async function drillInto(path: string, label?: string) {
  if (loadingDrill.value) return;
  loadingDrill.value = true;
  try {
    if (stack.value.length === 0 && store.scanSummary) {
      resetRootStack();
    }
    const children = await api.inspectDirectoryInsights(path);
    const segLabel =
      label || path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;
    stack.value.push({
      label: segLabel,
      path,
      items: children,
    });
    filterGroup.value = "all";
    searchQuery.value = "";
  } catch (e) {
    store.showToast(String(e), "err");
  } finally {
    loadingDrill.value = false;
  }
}

function jumpToBreadcrumb(index: number) {
  stack.value = stack.value.slice(0, index + 1);
  filterGroup.value = "all";
}

function goUp() {
  if (stack.value.length > 1) {
    stack.value.pop();
    filterGroup.value = "all";
  }
}

async function uninstallApp(appId: string, displayName: string) {
  try {
    const launched = await api.launchAppUninstaller(appId);
    store.showToast(
      t("insights.uninstallLaunched", { name: launched || displayName }),
      "ok",
      6000
    );
  } catch (e) {
    store.showToast(String(e), "err");
  }
}

watch(
  () => store.scanSummary?.scanId,
  () => {
    resetRootStack();
  }
);

watch(
  () => store.insightsPendingDrillPath,
  async (pending) => {
    if (pending) {
      const target = pending;
      store.insightsPendingDrillPath = null;
      resetRootStack();
      await drillInto(target);
    }
  }
);

onMounted(async () => {
  resetRootStack();
  if (store.insightsPendingDrillPath) {
    const target = store.insightsPendingDrillPath;
    store.insightsPendingDrillPath = null;
    await drillInto(target);
  }
});

const filterTabs: Array<{ id: PurposeGroup; labelKey: string }> = [
  { id: "all", labelKey: "insights.filterAll" },
  { id: "apps", labelKey: "insights.filterApps" },
  { id: "games", labelKey: "insights.filterGames" },
  { id: "dev", labelKey: "insights.filterDev" },
  { id: "data", labelKey: "insights.filterData" },
  { id: "unknown", labelKey: "insights.filterUnknown" },
];
</script>

<template>
  <div class="space-y-4 pb-8">
    <!-- Header -->
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h2 class="text-lg font-bold text-slate-900 dark:text-white">
          {{ t("insights.title") }}
        </h2>
        <p class="text-xs text-slate-500 dark:text-slate-400">
          {{ t("insights.subtitle") }}
        </p>
      </div>

      <button
        type="button"
        @click="store.openAppsSettings()"
        class="inline-flex shrink-0 items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3.5 py-2 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-800 dark:bg-slate-900 dark:text-slate-200 cursor-pointer"
      >
        <ExternalLink class="h-3.5 w-3.5 text-indigo-500" />
        {{ t("actions.openAppsSettings") }}
      </button>
    </div>

    <!-- Pre-scan empty state -->
    <div
      v-if="!store.scanSummary"
      class="flex flex-col items-center justify-center rounded-2xl border border-dashed border-slate-300 bg-white/80 py-20 px-6 text-center dark:border-slate-800 dark:bg-slate-900/60"
    >
      <div class="flex h-12 w-12 items-center justify-center rounded-2xl bg-indigo-50 text-indigo-600 dark:bg-indigo-500/15 dark:text-indigo-400">
        <FolderSearch class="h-6 w-6" />
      </div>
      <p class="mt-4 max-w-md text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
        {{ t("insights.emptyPreScan") }}
      </p>
      <button
        type="button"
        @click="store.startScan()"
        class="mt-4 inline-flex items-center gap-2 rounded-xl bg-indigo-600 px-5 py-2.5 text-xs font-semibold text-white hover:bg-indigo-700 cursor-pointer"
      >
        <Play class="h-3.5 w-3.5 fill-current" />
        {{ t("actions.startScan") }} ({{ store.selectedRoot }})
      </button>
    </div>

    <template v-else>
      <!-- Breadcrumb Navigation Bar -->
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-slate-200 bg-white px-3.5 py-2.5 dark:border-slate-800 dark:bg-slate-900">
        <div class="flex flex-wrap items-center gap-1 text-xs">
          <button
            v-if="stack.length > 1"
            type="button"
            @click="goUp()"
            class="mr-1.5 inline-flex items-center gap-1 rounded-lg bg-slate-100 px-2 py-1 text-[11px] font-medium text-slate-700 hover:bg-slate-200 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
          >
            <ArrowLeft class="h-3 w-3" />
            {{ t("insights.goUp") }}
          </button>

          <template v-for="(crumb, idx) in stack" :key="crumb.path">
            <ChevronRight v-if="idx > 0" class="h-3.5 w-3.5 text-slate-400" />
            <button
              type="button"
              @click="jumpToBreadcrumb(idx)"
              class="rounded-md px-1.5 py-0.5 font-mono transition-colors cursor-pointer"
              :class="
                idx === stack.length - 1
                  ? 'font-bold text-indigo-700 bg-indigo-50 dark:bg-indigo-500/15 dark:text-indigo-300'
                  : 'text-slate-600 hover:bg-slate-100 dark:text-slate-400 dark:hover:bg-slate-800'
              "
            >
              {{ crumb.label }}
            </button>
          </template>
        </div>

        <button
          v-if="currentLevel"
          type="button"
          @click="store.openPath(currentLevel.path)"
          class="inline-flex items-center gap-1 text-xs font-medium text-indigo-600 hover:underline dark:text-indigo-400 cursor-pointer"
        >
          <FolderOpen class="h-3.5 w-3.5" />
          {{ t("actions.openFolder") }}
        </button>
      </div>

      <!-- Filter Chips + Search -->
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex flex-wrap items-center gap-1.5">
          <button
            v-for="tab in filterTabs"
            :key="tab.id"
            type="button"
            @click="filterGroup = tab.id"
            class="rounded-full px-3 py-1 text-xs font-medium transition-colors cursor-pointer"
            :class="
              filterGroup === tab.id
                ? 'bg-slate-900 text-white dark:bg-indigo-600'
                : 'bg-white border border-slate-200 text-slate-600 hover:bg-slate-50 dark:bg-slate-900 dark:border-slate-800 dark:text-slate-300'
            "
          >
            {{ t(tab.labelKey) }}
          </button>
        </div>

        <div class="relative w-full sm:w-64">
          <Search class="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-slate-400" />
          <input
            v-model="searchQuery"
            type="text"
            :placeholder="t('insights.searchPlaceholder')"
            class="w-full rounded-xl border border-slate-200 bg-white pl-9 pr-3 py-1.5 text-xs text-slate-800 outline-none focus:border-indigo-500 dark:border-slate-800 dark:bg-slate-900 dark:text-slate-100"
          />
        </div>
      </div>

      <!-- Loading drill-down spinner -->
      <div
        v-if="loadingDrill"
        class="flex items-center justify-center gap-2.5 rounded-2xl border border-slate-200 bg-white py-16 text-xs text-slate-500 dark:border-slate-800 dark:bg-slate-900 dark:text-slate-400"
      >
        <Loader2 class="h-4 w-4 animate-spin text-indigo-600" />
        <span>{{ t("insights.loadingChildren") }}</span>
      </div>

      <!-- Directory Insights Cards -->
      <div
        v-else-if="filteredItems.length === 0"
        class="rounded-2xl border border-slate-200 bg-white py-14 text-center text-xs text-slate-500 dark:border-slate-800 dark:bg-slate-900 dark:text-slate-400"
      >
        {{ t("insights.empty") }}
      </div>

      <div v-else class="space-y-3">
        <div
          v-for="item in filteredItems"
          :key="item.path"
          class="rounded-xl border border-slate-200/90 bg-white p-4 shadow-xs hover:border-slate-300 transition-all dark:border-slate-800 dark:bg-slate-900 dark:hover:border-slate-700"
        >
          <div class="flex flex-wrap items-start justify-between gap-3">
            <div class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-2">
                <h3 class="text-sm font-bold text-slate-900 dark:text-white">
                  {{ item.name }}
                </h3>
                <span
                  class="inline-flex items-center rounded-full px-2 py-0.5 text-[11px] font-semibold ring-1 ring-inset"
                  :class="badgeClass(item.purpose)"
                >
                  {{ locale === "en-US" ? item.tagEn : item.tagZh }}
                </span>
                <span
                  v-if="item.matchedApp"
                  class="rounded-md bg-slate-100 px-2 py-0.5 text-[11px] font-medium text-slate-700 dark:bg-slate-800 dark:text-slate-300"
                >
                  {{ item.matchedApp.displayName }}
                </span>
              </div>

              <div class="mt-0.5 font-mono text-[11px] text-slate-400 truncate">
                {{ item.path }}
              </div>

              <p class="mt-2 text-xs text-slate-600 dark:text-slate-300 leading-relaxed">
                {{ locale === "en-US" ? item.descriptionEn : item.descriptionZh }}
              </p>

              <!-- Relative size bar -->
              <div class="mt-2.5 h-1.5 w-full max-w-md overflow-hidden rounded-full bg-slate-100 dark:bg-slate-800">
                <div
                  class="h-full rounded-full bg-indigo-500"
                  :style="{
                    width: `${Math.max(2, Math.round((item.physicalBytes / maxBytes) * 100))}%`,
                  }"
                />
              </div>
            </div>

            <!-- Right size + actions -->
            <div class="flex flex-col items-end gap-2 shrink-0">
              <div class="text-right">
                <div class="text-base font-bold tabular-nums text-slate-900 dark:text-white">
                  {{ formatBytes(item.physicalBytes) }}
                </div>
                <div class="text-[11px] text-slate-400 tabular-nums">
                  {{ t("dashboard.filesUnit", { count: formatCount(item.fileCount) }) }}
                </div>
              </div>

              <div class="flex flex-wrap items-center justify-end gap-1.5">
                <button
                  v-if="item.matchedApp?.hasUninstaller"
                  type="button"
                  @click="uninstallApp(item.matchedApp.appId, item.matchedApp.displayName)"
                  class="inline-flex items-center gap-1 rounded-lg bg-rose-600 px-2.5 py-1.5 text-xs font-semibold text-white hover:bg-rose-700 cursor-pointer"
                >
                  <PackageX class="h-3.5 w-3.5" />
                  {{ t("insights.uninstallBtn") }}
                </button>

                <button
                  type="button"
                  @click="
                    store.openAiDiagnose({
                      path: item.path,
                      name: item.name,
                      knownBytes: item.physicalBytes,
                      knownFiles: item.fileCount,
                    })
                  "
                  class="inline-flex items-center gap-1 rounded-lg bg-violet-50 px-2.5 py-1.5 text-xs font-semibold text-violet-700 hover:bg-violet-100 dark:bg-violet-500/15 dark:text-violet-300 dark:hover:bg-violet-500/25 cursor-pointer"
                >
                  <Sparkles class="h-3.5 w-3.5" />
                  {{ t("ai.diagnoseBtn") }}
                </button>

                <button
                  v-if="item.canDrillDown"
                  type="button"
                  @click="drillInto(item.path, item.name)"
                  class="inline-flex items-center gap-1 rounded-lg bg-indigo-50 px-2.5 py-1.5 text-xs font-semibold text-indigo-700 hover:bg-indigo-100 dark:bg-indigo-500/15 dark:text-indigo-300 dark:hover:bg-indigo-500/25 cursor-pointer"
                >
                  <FolderSearch class="h-3.5 w-3.5" />
                  {{ t("insights.drillDown") }}
                </button>

                <button
                  type="button"
                  @click="store.openPath(item.path)"
                  class="inline-flex items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 py-1.5 text-xs font-medium text-slate-600 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-300 cursor-pointer"
                >
                  <FolderOpen class="h-3.5 w-3.5" />
                  {{ t("actions.openFolder") }}
                </button>
              </div>
            </div>
          </div>
        </div>
      </div>
    </template>
  </div>
</template>
