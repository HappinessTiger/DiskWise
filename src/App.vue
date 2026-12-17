<script setup lang="ts">
import { onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import {
  FolderSearch,
  HardDrive,
  History,
  Info,
  Languages,
  LayoutDashboard,
  Loader2,
  Moon,
  Play,
  Radar,
  Shield,
  ShieldCheck,
  Sparkles,
  Sun,
  Wrench,
} from "@lucide/vue";
import AboutModal from "@/components/AboutModal.vue";
import AiConfigModal from "@/components/AiConfigModal.vue";
import AiDiagnoseModal from "@/components/AiDiagnoseModal.vue";
import CleanupModals from "@/components/CleanupModals.vue";
import CleanupView from "@/views/CleanupView.vue";
import DashboardView from "@/views/DashboardView.vue";
import DirectoryInsightsView from "@/views/DirectoryInsightsView.vue";
import HistoryView from "@/views/HistoryView.vue";
import LargeFilesView from "@/views/LargeFilesView.vue";
import ToolboxView from "@/views/ToolboxView.vue";
import { type NavTab, useDiskWiseStore } from "@/stores/diskwiseStore";
import { formatBytes } from "@/utils/format";

const store = useDiskWiseStore();
const { t, locale } = useI18n();
const showAboutModal = ref(false);

const navItems: Array<{ id: NavTab; icon: unknown; labelKey: string }> = [
  { id: "dashboard", icon: LayoutDashboard, labelKey: "nav.dashboard" },
  { id: "cleanup", icon: Sparkles, labelKey: "nav.cleanup" },
  { id: "insights", icon: FolderSearch, labelKey: "nav.insights" },
  { id: "radar", icon: Radar, labelKey: "nav.radar" },
  { id: "history", icon: History, labelKey: "nav.history" },
  { id: "toolbox", icon: Wrench, labelKey: "nav.toolbox" },
];

function toggleLocale() {
  const next = locale.value === "zh-CN" ? "en-US" : "zh-CN";
  locale.value = next;
  localStorage.setItem("diskwise.locale", next);
}

onMounted(() => {
  store.init();
});
</script>

<template>
  <div class="flex h-screen w-screen overflow-hidden bg-slate-50 text-slate-900 dark:bg-slate-950 dark:text-slate-100">
    <!-- Left Navigation Rail -->
    <aside class="flex w-[220px] shrink-0 flex-col justify-between border-r border-slate-200/90 bg-white dark:border-slate-800 dark:bg-slate-900">
      <div>
        <!-- Brand Header (clickable to open About & Open-Source info) -->
        <button
          type="button"
          @click="showAboutModal = true"
          :title="t('about.tooltip')"
          class="flex w-full items-center justify-between gap-2 px-4 py-4 border-b border-slate-100 hover:bg-slate-50/80 transition-colors text-left dark:border-slate-800/80 dark:hover:bg-slate-800/40 cursor-pointer"
        >
          <div class="flex items-center gap-2.5 min-w-0">
            <div class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-gradient-to-br from-slate-900 to-indigo-700 text-white shadow-xs">
              <HardDrive class="h-4.5 w-4.5 text-emerald-400" />
            </div>
            <div class="min-w-0">
              <div class="flex items-baseline gap-1.5">
                <span class="text-sm font-bold tracking-tight text-slate-900 dark:text-white">
                  {{ t("app.name") }}
                </span>
                <span class="text-xs font-medium text-indigo-600 dark:text-indigo-400">
                  {{ t("app.subtitle") }}
                </span>
              </div>
              <div class="text-[10px] text-slate-400">v{{ store.runtimeInfo.version }} · MIT</div>
            </div>
          </div>
          <Info class="h-3.5 w-3.5 shrink-0 text-slate-400" />
        </button>

        <!-- Nav Buttons -->
        <nav class="p-2.5 space-y-1">
          <button
            v-for="item in navItems"
            :key="item.id"
            type="button"
            @click="store.activeTab = item.id"
            class="flex w-full items-center justify-between rounded-xl px-3 py-2.5 text-xs font-medium transition-colors cursor-pointer"
            :class="
              store.activeTab === item.id
                ? 'bg-indigo-50 text-indigo-700 font-semibold dark:bg-indigo-500/15 dark:text-indigo-300'
                : 'text-slate-600 hover:bg-slate-100/80 hover:text-slate-900 dark:text-slate-400 dark:hover:bg-slate-800/70 dark:hover:text-slate-100'
            "
          >
            <span class="flex items-center gap-2.5">
              <component :is="item.icon" class="h-4 w-4 shrink-0" />
              <span>{{ t(item.labelKey) }}</span>
            </span>

            <span
              v-if="item.id === 'cleanup' && store.diagnostics"
              class="rounded-full bg-emerald-100 px-1.5 py-0.5 text-[10px] font-semibold tabular-nums text-emerald-700 dark:bg-emerald-500/20 dark:text-emerald-300"
            >
              {{ store.diagnostics.tierTotals.safeCount }}
            </span>
            <span
              v-else-if="item.id === 'insights' && store.dirInsights.length > 0"
              class="rounded-full bg-indigo-100 px-1.5 py-0.5 text-[10px] font-semibold tabular-nums text-indigo-700 dark:bg-indigo-500/20 dark:text-indigo-300"
            >
              {{ store.dirInsights.length }}
            </span>
          </button>
        </nav>
      </div>

      <!-- Footer Status & Toggles -->
      <div class="p-3 border-t border-slate-100 dark:border-slate-800/80 space-y-2.5">
        <button
          type="button"
          @click="store.openAiConfig()"
          class="flex w-full items-center justify-between gap-2 rounded-lg border border-violet-200/80 bg-violet-50/70 px-2.5 py-2 text-[11px] font-semibold text-violet-700 hover:bg-violet-100/80 transition-colors dark:border-violet-800/60 dark:bg-violet-950/30 dark:text-violet-300 dark:hover:bg-violet-900/40 cursor-pointer"
        >
          <span class="flex items-center gap-1.5 min-w-0">
            <Sparkles class="h-3.5 w-3.5 shrink-0" />
            <span class="truncate">{{ t("ai.configNavBtn") }}</span>
          </span>
          <span class="flex items-center gap-1 shrink-0 text-[10px] font-medium">
            <span
              class="h-1.5 w-1.5 rounded-full"
              :class="store.aiConfigReady ? 'bg-emerald-500' : 'bg-slate-400'"
            />
            <span>
              {{ store.aiConfigReady ? t("ai.configuredBadge") : t("ai.unconfiguredBadge") }}
            </span>
          </span>
        </button>

        <div
          class="flex items-center justify-between gap-1.5 rounded-lg px-2.5 py-1.5 text-[11px] font-medium"
          :class="
            store.runtimeInfo.isElevated
              ? 'bg-amber-50 text-amber-700 dark:bg-amber-500/15 dark:text-amber-300'
              : 'bg-slate-100 text-slate-600 dark:bg-slate-800 dark:text-slate-400'
          "
        >
          <span class="flex items-center gap-1.5 min-w-0">
            <ShieldCheck v-if="store.runtimeInfo.isElevated" class="h-3.5 w-3.5 shrink-0" />
            <Shield v-else class="h-3.5 w-3.5 shrink-0" />
            <span class="truncate">
              {{ store.runtimeInfo.isElevated ? t("app.elevated") : t("app.standard") }}
            </span>
          </span>
          <button
            v-if="!store.runtimeInfo.isElevated"
            type="button"
            @click="store.relaunchAsAdmin()"
            class="shrink-0 rounded bg-indigo-600 px-1.5 py-0.5 text-[10px] font-semibold text-white hover:bg-indigo-700 cursor-pointer"
          >
            {{ t("app.relaunchAdmin") }}
          </button>
        </div>

        <div class="flex items-center gap-1.5">
          <button
            type="button"
            @click="toggleLocale"
            class="flex flex-1 items-center justify-center gap-1.5 rounded-lg border border-slate-200 py-1.5 text-[11px] font-medium text-slate-600 hover:bg-slate-50 dark:border-slate-800 dark:text-slate-300 dark:hover:bg-slate-800 cursor-pointer"
          >
            <Languages class="h-3.5 w-3.5" />
            <span>{{ locale === "zh-CN" ? "EN" : "中文" }}</span>
          </button>
          <button
            type="button"
            @click="store.toggleTheme()"
            class="flex items-center justify-center rounded-lg border border-slate-200 px-2.5 py-1.5 text-slate-600 hover:bg-slate-50 dark:border-slate-800 dark:text-slate-300 dark:hover:bg-slate-800 cursor-pointer"
          >
            <Sun v-if="store.darkMode" class="h-3.5 w-3.5" />
            <Moon v-else class="h-3.5 w-3.5" />
          </button>
        </div>
      </div>
    </aside>

    <!-- Main Content Column -->
    <div class="flex flex-1 flex-col min-w-0 overflow-hidden">
      <!-- Top Action Bar -->
      <header class="flex h-14 shrink-0 items-center justify-between gap-4 border-b border-slate-200/90 bg-white/90 px-6 backdrop-blur-xs dark:border-slate-800 dark:bg-slate-900/90">
        <div class="flex items-center gap-3 min-w-0">
          <label class="flex items-center gap-2">
            <HardDrive class="h-4 w-4 text-indigo-600 dark:text-indigo-400 shrink-0" />
            <select
              v-model="store.selectedRoot"
              :disabled="store.isScanning || store.isCleaning"
              class="rounded-lg border border-slate-200 bg-slate-50 px-2.5 py-1.5 text-xs font-semibold text-slate-800 outline-none focus:border-indigo-500 disabled:opacity-60 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-100"
            >
              <option
                v-for="d in store.drives"
                :key="d.rootPath"
                :value="d.rootPath"
              >
                {{ d.rootPath }} {{ d.label ? `(${d.label})` : "" }}
                {{ d.isSystemDrive ? `[${t("drive.systemBadge")}]` : "" }} ·
                {{
                  t("drive.freeOf", {
                    free: formatBytes(d.freeBytes),
                    total: formatBytes(d.totalBytes),
                  })
                }}
              </option>
            </select>
          </label>
        </div>

        <div class="flex items-center gap-2.5 shrink-0">
          <button
            type="button"
            :disabled="store.isScanning || store.isCleaning"
            @click="store.startScan()"
            class="inline-flex items-center gap-1.5 rounded-xl bg-indigo-600 px-4 py-2 text-xs font-semibold text-white shadow-xs hover:bg-indigo-700 disabled:opacity-50 transition-colors cursor-pointer"
          >
            <Loader2 v-if="store.isScanning" class="h-3.5 w-3.5 animate-spin" />
            <Play v-else class="h-3.5 w-3.5 fill-current" />
            <span>
              {{ store.scanSummary ? t("actions.rescan") : t("actions.startScan") }}
            </span>
          </button>
        </div>
      </header>

      <!-- Scrollable View Area -->
      <main class="flex-1 overflow-y-auto px-6 pt-5">
        <DashboardView v-if="store.activeTab === 'dashboard'" />
        <CleanupView v-else-if="store.activeTab === 'cleanup'" />
        <DirectoryInsightsView v-else-if="store.activeTab === 'insights'" />
        <LargeFilesView v-else-if="store.activeTab === 'radar'" />
        <HistoryView v-else-if="store.activeTab === 'history'" />
        <ToolboxView v-else-if="store.activeTab === 'toolbox'" />
      </main>
    </div>

    <!-- Cleanup, AI Diagnose & About Modals -->
    <CleanupModals />
    <AiDiagnoseModal />
    <AiConfigModal />
    <AboutModal :open="showAboutModal" @close="showAboutModal = false" />

    <!-- Contextual Toast -->
    <div
      v-if="store.toastState"
      class="fixed top-16 right-6 z-50 max-w-md rounded-xl border px-4 py-2.5 text-xs font-medium shadow-lg"
      :class="
        store.toastState.kind === 'ok'
          ? 'border-emerald-200 bg-emerald-50 text-emerald-800 dark:border-emerald-900 dark:bg-emerald-950 dark:text-emerald-200'
          : store.toastState.kind === 'info'
            ? 'border-indigo-200 bg-indigo-50 text-indigo-800 dark:border-indigo-900 dark:bg-indigo-950 dark:text-indigo-200'
            : 'border-rose-200 bg-rose-50 text-rose-700 dark:border-rose-900 dark:bg-rose-950 dark:text-rose-200'
      "
    >
      {{ store.toastState.text }}
    </div>
  </div>
</template>
