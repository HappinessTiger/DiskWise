<script setup lang="ts">
import { reactive, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import {
  AlertTriangle,
  CheckCircle2,
  Eye,
  EyeOff,
  KeyRound,
  Loader2,
  Lock,
  Sparkles,
  X,
  Zap,
} from "@lucide/vue";
import { api } from "@/api/tauri";
import { useDiskWiseStore } from "@/stores/diskwiseStore";
import type { AiProviderConfig } from "@/types/diskwise";

interface ProviderPreset {
  id: string;
  labelKey: string;
  baseUrl: string;
  model: string;
}

const presets: ProviderPreset[] = [
  {
    id: "deepseek",
    labelKey: "ai.presetDeepseek",
    baseUrl: "https://api.deepseek.com/v1",
    model: "deepseek-chat",
  },
  {
    id: "qwen",
    labelKey: "ai.presetQwen",
    baseUrl: "https://dashscope.aliyuncs.com/compatible-mode/v1",
    model: "qwen-plus",
  },
  {
    id: "zhipu",
    labelKey: "ai.presetZhipu",
    baseUrl: "https://open.bigmodel.cn/api/paas/v4",
    model: "glm-4-flash",
  },
  {
    id: "siliconflow",
    labelKey: "ai.presetSiliconflow",
    baseUrl: "https://api.siliconflow.cn/v1",
    model: "Qwen/Qwen2.5-72B-Instruct",
  },
  {
    id: "openai",
    labelKey: "ai.presetOpenai",
    baseUrl: "https://api.openai.com/v1",
    model: "gpt-4o-mini",
  },
  {
    id: "ollama",
    labelKey: "ai.presetOllama",
    baseUrl: "http://localhost:11434/v1",
    model: "qwen2.5:7b",
  },
  {
    id: "custom",
    labelKey: "ai.presetCustom",
    baseUrl: "",
    model: "",
  },
];

const store = useDiskWiseStore();
const { t } = useI18n();

const form = reactive<AiProviderConfig>({
  presetId: "deepseek",
  baseUrl: "https://api.deepseek.com/v1",
  apiKey: "",
  model: "deepseek-chat",
});

const showKey = ref(false);
const isTesting = ref(false);
const isSaving = ref(false);
const testSuccess = ref<string | null>(null);
const testError = ref<string | null>(null);

watch(
  () => store.showAiConfigModal,
  (open) => {
    if (open) {
      form.presetId = store.aiConfig.presetId || "deepseek";
      form.baseUrl = store.aiConfig.baseUrl || "https://api.deepseek.com/v1";
      form.apiKey = store.aiConfig.apiKey || "";
      form.model = store.aiConfig.model || "deepseek-chat";
      showKey.value = false;
      testSuccess.value = null;
      testError.value = null;
    }
  }
);

function selectPreset(preset: ProviderPreset) {
  form.presetId = preset.id;
  testSuccess.value = null;
  testError.value = null;
  if (preset.id !== "custom") {
    form.baseUrl = preset.baseUrl;
    form.model = preset.model;
  }
}

async function handleTest() {
  if (isTesting.value) return;
  isTesting.value = true;
  testSuccess.value = null;
  testError.value = null;
  try {
    const msg = await api.testAiConfig({ ...form });
    testSuccess.value = msg;
  } catch (e) {
    testError.value = String(e);
  } finally {
    isTesting.value = false;
  }
}

async function handleSave() {
  if (isSaving.value) return;
  isSaving.value = true;
  testError.value = null;
  try {
    await store.saveAiProviderConfig({ ...form });
    store.showToast(t("ai.savedToast"), "ok", 3500);
    store.showAiConfigModal = false;
  } catch (e) {
    testError.value = String(e);
  } finally {
    isSaving.value = false;
  }
}
</script>

<template>
  <div
    v-if="store.showAiConfigModal"
    class="fixed inset-0 z-[60] flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4"
  >
    <div
      class="w-full max-w-xl rounded-2xl border border-slate-200 bg-white shadow-2xl dark:border-slate-800 dark:bg-slate-900 overflow-hidden"
    >
      <!-- Header -->
      <div class="flex items-center justify-between border-b border-slate-100 px-5 py-4 dark:border-slate-800">
        <div class="flex items-center gap-2.5">
          <div class="flex h-8 w-8 items-center justify-center rounded-xl bg-gradient-to-br from-indigo-500 to-violet-600 text-white">
            <Sparkles class="h-4 w-4" />
          </div>
          <div>
            <h3 class="text-sm font-bold text-slate-900 dark:text-white">
              {{ t("ai.configModalTitle") }}
            </h3>
            <p class="text-[11px] text-slate-500 dark:text-slate-400">
              {{ t("ai.configModalDesc") }}
            </p>
          </div>
        </div>
        <button
          type="button"
          @click="store.showAiConfigModal = false"
          class="rounded-lg p-1 text-slate-400 hover:bg-slate-100 hover:text-slate-600 dark:hover:bg-slate-800 cursor-pointer"
        >
          <X class="h-4 w-4" />
        </button>
      </div>

      <!-- Body -->
      <div class="p-5 space-y-4 max-h-[72vh] overflow-y-auto">
        <!-- Presets -->
        <div>
          <label class="block text-xs font-semibold text-slate-700 dark:text-slate-300 mb-2">
            {{ t("ai.presetsLabel") }}
          </label>
          <div class="flex flex-wrap gap-1.5">
            <button
              v-for="p in presets"
              :key="p.id"
              type="button"
              @click="selectPreset(p)"
              class="rounded-lg px-2.5 py-1.5 text-xs font-medium transition-colors cursor-pointer"
              :class="
                form.presetId === p.id
                  ? 'bg-indigo-600 text-white shadow-xs'
                  : 'border border-slate-200 bg-slate-50 text-slate-700 hover:bg-slate-100 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-300 dark:hover:bg-slate-700'
              "
            >
              {{ t(p.labelKey) }}
            </button>
          </div>
        </div>

        <!-- Base URL -->
        <div>
          <label class="block text-xs font-semibold text-slate-700 dark:text-slate-300 mb-1.5">
            {{ t("ai.baseUrlLabel") }}
          </label>
          <input
            v-model="form.baseUrl"
            type="text"
            placeholder="https://api.deepseek.com/v1"
            class="w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-900 outline-none focus:border-indigo-500 focus:bg-white dark:border-slate-700 dark:bg-slate-800/80 dark:text-slate-100 dark:focus:bg-slate-800"
          />
        </div>

        <!-- API Key -->
        <div>
          <label class="flex items-center gap-1.5 text-xs font-semibold text-slate-700 dark:text-slate-300 mb-1.5">
            <KeyRound class="h-3.5 w-3.5 text-indigo-500" />
            <span>{{ t("ai.apiKeyLabel") }}</span>
          </label>
          <div class="relative">
            <input
              v-model="form.apiKey"
              :type="showKey ? 'text' : 'password'"
              :placeholder="t('ai.apiKeyPlaceholder')"
              autocomplete="off"
              class="w-full rounded-xl border border-slate-200 bg-slate-50/70 pl-3 pr-9 py-2 font-mono text-xs text-slate-900 outline-none focus:border-indigo-500 focus:bg-white dark:border-slate-700 dark:bg-slate-800/80 dark:text-slate-100 dark:focus:bg-slate-800"
            />
            <button
              type="button"
              @click="showKey = !showKey"
              class="absolute right-2.5 top-1/2 -translate-y-1/2 rounded p-1 text-slate-400 hover:text-slate-600 dark:hover:text-slate-200 cursor-pointer"
            >
              <EyeOff v-if="showKey" class="h-3.5 w-3.5" />
              <Eye v-else class="h-3.5 w-3.5" />
            </button>
          </div>
        </div>

        <!-- Model Name -->
        <div>
          <label class="block text-xs font-semibold text-slate-700 dark:text-slate-300 mb-1.5">
            {{ t("ai.modelLabel") }}
          </label>
          <input
            v-model="form.model"
            type="text"
            placeholder="deepseek-chat"
            class="w-full rounded-xl border border-slate-200 bg-slate-50/70 px-3 py-2 font-mono text-xs text-slate-900 outline-none focus:border-indigo-500 focus:bg-white dark:border-slate-700 dark:bg-slate-800/80 dark:text-slate-100 dark:focus:bg-slate-800"
          />
        </div>

        <!-- Test Result Feedback -->
        <div
          v-if="testSuccess"
          class="flex items-start gap-2 rounded-xl border border-emerald-200 bg-emerald-50 px-3.5 py-2.5 text-xs text-emerald-800 dark:border-emerald-900/60 dark:bg-emerald-950/40 dark:text-emerald-200"
        >
          <CheckCircle2 class="h-4 w-4 shrink-0 mt-0.5 text-emerald-600 dark:text-emerald-400" />
          <span class="break-all">{{ testSuccess }}</span>
        </div>

        <div
          v-if="testError"
          class="flex items-start gap-2 rounded-xl border border-rose-200 bg-rose-50 px-3.5 py-2.5 text-xs text-rose-700 dark:border-rose-900/60 dark:bg-rose-950/40 dark:text-rose-200"
        >
          <AlertTriangle class="h-4 w-4 shrink-0 mt-0.5 text-rose-600 dark:text-rose-400" />
          <span class="break-all">{{ testError }}</span>
        </div>

        <!-- Local Storage Security Notice -->
        <div class="flex items-start gap-2 rounded-xl bg-slate-50 px-3.5 py-2.5 text-[11px] text-slate-500 dark:bg-slate-800/60 dark:text-slate-400">
          <Lock class="h-3.5 w-3.5 shrink-0 mt-0.5 text-slate-400" />
          <span>{{ t("ai.privacyStorageHint") }}</span>
        </div>
      </div>

      <!-- Footer -->
      <div class="flex flex-wrap items-center justify-between gap-2 border-t border-slate-100 bg-slate-50/70 px-5 py-3.5 dark:border-slate-800 dark:bg-slate-900/50">
        <button
          type="button"
          :disabled="isTesting"
          @click="handleTest"
          class="inline-flex items-center gap-1.5 rounded-xl border border-indigo-200 bg-indigo-50 px-3.5 py-2 text-xs font-semibold text-indigo-700 hover:bg-indigo-100 disabled:opacity-50 dark:border-indigo-500/30 dark:bg-indigo-500/15 dark:text-indigo-300 dark:hover:bg-indigo-500/25 cursor-pointer"
        >
          <Loader2 v-if="isTesting" class="h-3.5 w-3.5 animate-spin" />
          <Zap v-else class="h-3.5 w-3.5" />
          <span>{{ isTesting ? t("ai.testingBtn") : t("ai.testBtn") }}</span>
        </button>

        <div class="flex items-center gap-2">
          <button
            type="button"
            @click="store.showAiConfigModal = false"
            class="rounded-xl border border-slate-200 bg-white px-4 py-2 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
          >
            {{ t("actions.cancel") }}
          </button>
          <button
            type="button"
            :disabled="isSaving"
            @click="handleSave"
            class="inline-flex items-center gap-1.5 rounded-xl bg-indigo-600 px-4 py-2 text-xs font-semibold text-white hover:bg-indigo-700 disabled:opacity-50 cursor-pointer"
          >
            <Loader2 v-if="isSaving" class="h-3.5 w-3.5 animate-spin" />
            <span>{{ t("ai.saveBtn") }}</span>
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
