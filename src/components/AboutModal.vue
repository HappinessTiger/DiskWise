<script setup lang="ts">
import { useI18n } from "vue-i18n";
import {
  CheckCircle2,
  ExternalLink,
  FolderOpen,
  HardDrive,
  ShieldCheck,
  X,
} from "@lucide/vue";
import { api } from "@/api/tauri";
import {
  GITHUB_ISSUES_URL,
  GITHUB_RELEASES_URL,
  GITHUB_REPO_URL,
} from "@/config/appMeta";
import { useDiskWiseStore } from "@/stores/diskwiseStore";

defineProps<{
  open: boolean;
}>();

const emit = defineEmits<{
  (e: "close"): void;
}>();

const store = useDiskWiseStore();
const { t } = useI18n();

async function openUrl(url: string) {
  try {
    await api.openExternalUrl(url);
  } catch (e) {
    store.showToast(String(e), "err");
  }
}
</script>

<template>
  <div
    v-if="open"
    class="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4"
    @click.self="emit('close')"
  >
    <div
      class="w-full max-w-lg rounded-2xl border border-slate-200 bg-white shadow-2xl dark:border-slate-800 dark:bg-slate-900 overflow-hidden"
    >
      <!-- Header -->
      <div class="flex items-center justify-between border-b border-slate-100 px-5 py-4 dark:border-slate-800">
        <div class="flex items-center gap-3">
          <div class="flex h-10 w-10 items-center justify-center rounded-xl bg-gradient-to-br from-slate-900 to-indigo-700 text-white shadow-xs">
            <HardDrive class="h-5 w-5 text-emerald-400" />
          </div>
          <div>
            <div class="flex items-center gap-2">
              <h3 class="text-sm font-bold text-slate-900 dark:text-white">
                {{ t("about.title") }}
              </h3>
              <span class="rounded-full bg-indigo-100 px-2 py-0.5 font-mono text-[10px] font-semibold text-indigo-700 dark:bg-indigo-500/20 dark:text-indigo-300">
                v{{ store.runtimeInfo.version }}
              </span>
            </div>
            <p class="text-[11px] text-slate-500 dark:text-slate-400">
              Tauri 2 · Rust · Vue 3 · MIT Open Source
            </p>
          </div>
        </div>

        <button
          type="button"
          @click="emit('close')"
          class="rounded-lg p-1 text-slate-400 hover:bg-slate-100 hover:text-slate-600 dark:hover:bg-slate-800 cursor-pointer"
        >
          <X class="h-4 w-4" />
        </button>
      </div>

      <!-- Body -->
      <div class="p-5 space-y-4">
        <p class="text-xs leading-relaxed text-slate-600 dark:text-slate-300">
          {{ t("about.desc") }}
        </p>

        <!-- Hard Safety Promises -->
        <div class="rounded-xl border border-emerald-200/80 bg-emerald-50/50 p-3.5 space-y-2 dark:border-emerald-900/50 dark:bg-emerald-950/25">
          <div class="flex items-center gap-1.5 text-xs font-bold text-emerald-900 dark:text-emerald-300">
            <ShieldCheck class="h-4 w-4 text-emerald-600 dark:text-emerald-400" />
            <span>{{ t("about.promisesTitle") }}</span>
          </div>
          <ul class="space-y-1.5 text-[11px] text-emerald-900/90 dark:text-emerald-200/90">
            <li
              v-for="idx in [1, 2, 3, 4]"
              :key="idx"
              class="flex items-start gap-1.5"
            >
              <CheckCircle2 class="h-3.5 w-3.5 shrink-0 mt-0.5 text-emerald-600 dark:text-emerald-400" />
              <span>{{ t(`about.promise${idx}`) }}</span>
            </li>
          </ul>
        </div>

        <!-- Runtime Info -->
        <div class="rounded-xl border border-slate-100 bg-slate-50/70 p-3 space-y-1.5 text-[11px] dark:border-slate-800 dark:bg-slate-950/50">
          <div class="flex items-center justify-between gap-2">
            <span class="text-slate-500 dark:text-slate-400">{{ t("about.licenseLabel") }}</span>
            <span class="font-semibold text-slate-800 dark:text-slate-200">MIT License</span>
          </div>
          <div class="flex items-center justify-between gap-2">
            <span class="text-slate-500 dark:text-slate-400">{{ t("about.modeLabel") }}</span>
            <span class="font-semibold text-slate-800 dark:text-slate-200">
              {{ store.runtimeInfo.isElevated ? t("app.elevated") : t("app.standard") }}
            </span>
          </div>
          <div v-if="store.runtimeInfo.auditLogDir" class="pt-1 border-t border-slate-200/60 dark:border-slate-800">
            <div class="text-slate-500 dark:text-slate-400 mb-0.5">{{ t("about.dataDirLabel") }}</div>
            <div class="font-mono text-[10px] text-slate-600 dark:text-slate-300 break-all">
              {{ store.runtimeInfo.auditLogDir }}
            </div>
          </div>
        </div>

        <!-- Quick Links -->
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
          <button
            type="button"
            @click="openUrl(GITHUB_REPO_URL)"
            class="inline-flex items-center justify-center gap-1.5 rounded-xl bg-slate-900 px-3 py-2 text-xs font-semibold text-white hover:bg-slate-800 dark:bg-indigo-600 dark:hover:bg-indigo-700 cursor-pointer"
          >
            <ExternalLink class="h-3.5 w-3.5" />
            <span>{{ t("about.repoBtn") }}</span>
          </button>
          <button
            type="button"
            @click="openUrl(GITHUB_RELEASES_URL)"
            class="inline-flex items-center justify-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-2 text-xs font-semibold text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
          >
            <ExternalLink class="h-3.5 w-3.5 text-indigo-500" />
            <span>{{ t("about.releasesBtn") }}</span>
          </button>
          <button
            type="button"
            @click="openUrl(GITHUB_ISSUES_URL)"
            class="inline-flex items-center justify-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-2 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
          >
            <ExternalLink class="h-3.5 w-3.5 text-slate-400" />
            <span>{{ t("about.issuesBtn") }}</span>
          </button>
          <button
            v-if="store.runtimeInfo.auditLogDir"
            type="button"
            @click="store.openPath(store.runtimeInfo.auditLogDir)"
            class="inline-flex items-center justify-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3 py-2 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
          >
            <FolderOpen class="h-3.5 w-3.5 text-indigo-500" />
            <span>{{ t("about.openDataDirBtn") }}</span>
          </button>
        </div>
      </div>

      <!-- Footer -->
      <div class="flex justify-end border-t border-slate-100 bg-slate-50/70 px-5 py-3 dark:border-slate-800 dark:bg-slate-900/50">
        <button
          type="button"
          @click="emit('close')"
          class="rounded-xl border border-slate-200 bg-white px-4 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
        >
          {{ t("actions.close") }}
        </button>
      </div>
    </div>
  </div>
</template>
