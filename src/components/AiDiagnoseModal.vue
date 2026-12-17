<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import {
  AlertTriangle,
  BookOpen,
  Check,
  ChevronDown,
  ChevronUp,
  Copy,
  FolderOpen,
  KeyRound,
  Loader2,
  RefreshCw,
  Settings,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  X,
} from "@lucide/vue";
import { api } from "@/api/tauri";
import { useDiskWiseStore } from "@/stores/diskwiseStore";
import type { AiDiagnosisResult, DiagnosisContext } from "@/types/diskwise";
import { formatBytes, formatCount } from "@/utils/format";

const store = useDiskWiseStore();
const { t, locale } = useI18n();

const context = ref<DiagnosisContext | null>(null);
const loadingContext = ref(false);
const contextError = ref<string | null>(null);

const result = ref<AiDiagnosisResult | null>(null);
const isDiagnosing = ref(false);
const diagnoseError = ref<string | null>(null);

const showPromptPreview = ref(false);
const copied = ref(false);

let requestSeq = 0;

async function copyPromptToClipboard() {
  const text = context.value?.promptText;
  if (!text) return;
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    document.body.removeChild(ta);
  }
  copied.value = true;
  store.showToast(t("ai.copiedToast"), "ok", 4500);
  setTimeout(() => {
    copied.value = false;
  }, 2200);
}

async function runDiagnosis() {
  if (!context.value || isDiagnosing.value) return;
  const seq = ++requestSeq;
  isDiagnosing.value = true;
  diagnoseError.value = null;
  result.value = null;
  try {
    const res = await api.runAiDiagnosis(context.value, locale.value);
    if (seq !== requestSeq) return;
    result.value = res;
  } catch (e) {
    if (seq !== requestSeq) return;
    diagnoseError.value = String(e);
  } finally {
    if (seq === requestSeq) {
      isDiagnosing.value = false;
    }
  }
}

async function initForCurrentTarget() {
  const target = store.aiDiagnoseTarget;
  if (!target) return;

  const seq = ++requestSeq;
  context.value = null;
  contextError.value = null;
  result.value = null;
  diagnoseError.value = null;
  isDiagnosing.value = false;
  showPromptPreview.value = false;
  copied.value = false;
  loadingContext.value = true;

  try {
    const ctx = await api.prepareAiDiagnosisContext(
      target.path,
      target.knownBytes,
      target.knownFiles,
      locale.value
    );
    if (seq !== requestSeq) return;
    context.value = ctx;
    loadingContext.value = false;

    if (store.aiConfigReady) {
      await runDiagnosis();
    }
  } catch (e) {
    if (seq !== requestSeq) return;
    contextError.value = String(e);
    loadingContext.value = false;
  }
}

watch(
  [() => store.showAiDiagnoseModal, () => store.aiDiagnoseTarget],
  ([open]) => {
    if (open) {
      initForCurrentTarget();
    } else {
      requestSeq += 1;
    }
  }
);

// Auto-run diagnosis immediately after the user finishes configuring an API key from inside this modal
watch(
  () => store.aiConfigVersion,
  () => {
    if (
      store.showAiDiagnoseModal &&
      context.value &&
      store.aiConfigReady &&
      !isDiagnosing.value &&
      !result.value
    ) {
      runDiagnosis();
    }
  }
);

const tierMeta = computed(() => {
  const tier = result.value?.safetyTier ?? "guided";
  switch (tier) {
    case "safe":
      return {
        label: t("ai.tierSafe"),
        badgeClass:
          "bg-emerald-100 text-emerald-800 ring-emerald-600/25 dark:bg-emerald-500/20 dark:text-emerald-300",
        bannerClass:
          "border-emerald-200 bg-emerald-50/70 dark:border-emerald-900/60 dark:bg-emerald-950/30",
        icon: ShieldCheck,
        iconClass: "text-emerald-600 dark:text-emerald-400",
      };
    case "rebuildable":
      return {
        label: t("ai.tierRebuildable"),
        badgeClass:
          "bg-amber-100 text-amber-800 ring-amber-600/25 dark:bg-amber-500/20 dark:text-amber-300",
        bannerClass:
          "border-amber-200 bg-amber-50/70 dark:border-amber-900/60 dark:bg-amber-950/30",
        icon: RefreshCw,
        iconClass: "text-amber-600 dark:text-amber-400",
      };
    case "protected":
      return {
        label: t("ai.tierProtected"),
        badgeClass:
          "bg-rose-100 text-rose-800 ring-rose-600/25 dark:bg-rose-500/20 dark:text-rose-300",
        bannerClass:
          "border-rose-200 bg-rose-50/70 dark:border-rose-900/60 dark:bg-rose-950/30",
        icon: ShieldAlert,
        iconClass: "text-rose-600 dark:text-rose-400",
      };
    default:
      return {
        label: t("ai.tierGuided"),
        badgeClass:
          "bg-orange-100 text-orange-800 ring-orange-600/25 dark:bg-orange-500/20 dark:text-orange-300",
        bannerClass:
          "border-orange-200 bg-orange-50/70 dark:border-orange-900/60 dark:bg-orange-950/30",
        icon: AlertTriangle,
        iconClass: "text-orange-600 dark:text-orange-400",
      };
  }
});

const confidenceLabel = computed(() => {
  const c = (result.value?.confidence ?? "medium").toLowerCase();
  if (c === "high") return t("ai.confidenceHigh");
  if (c === "low") return t("ai.confidenceLow");
  return t("ai.confidenceMedium");
});
</script>

<template>
  <div
    v-if="store.showAiDiagnoseModal && store.aiDiagnoseTarget"
    class="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/60 backdrop-blur-xs p-4"
  >
    <div
      class="flex w-full max-w-2xl max-h-[88vh] flex-col rounded-2xl border border-slate-200 bg-white shadow-2xl dark:border-slate-800 dark:bg-slate-900 overflow-hidden"
    >
      <!-- Header -->
      <div class="flex items-center justify-between gap-3 border-b border-slate-100 px-5 py-4 dark:border-slate-800 shrink-0">
        <div class="flex items-center gap-2.5 min-w-0">
          <div class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-gradient-to-br from-violet-600 to-indigo-600 text-white shadow-xs">
            <Sparkles class="h-4.5 w-4.5" />
          </div>
          <div class="min-w-0">
            <div class="flex items-center gap-2">
              <h3 class="text-base font-bold text-slate-900 dark:text-white">
                {{ t("ai.modalTitle") }}
              </h3>
              <span
                class="rounded-full px-2 py-0.5 text-[10px] font-semibold"
                :class="
                  store.aiConfigReady
                    ? 'bg-emerald-100 text-emerald-700 dark:bg-emerald-500/20 dark:text-emerald-300'
                    : 'bg-slate-100 text-slate-500 dark:bg-slate-800 dark:text-slate-400'
                "
              >
                {{
                  store.aiConfigReady
                    ? store.aiConfig.model
                    : t("ai.unconfiguredBadge")
                }}
              </span>
            </div>
            <p class="text-[11px] text-slate-500 dark:text-slate-400 truncate">
              {{ t("ai.modalSubtitle") }}
            </p>
          </div>
        </div>

        <div class="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            @click="store.openAiConfig()"
            class="inline-flex items-center gap-1 rounded-lg border border-slate-200 bg-white px-2.5 py-1.5 text-xs font-medium text-slate-600 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-300 dark:hover:bg-slate-700 cursor-pointer"
          >
            <Settings class="h-3.5 w-3.5" />
            <span>{{ t("ai.configBtn") }}</span>
          </button>
          <button
            type="button"
            @click="store.closeAiDiagnose()"
            class="rounded-lg p-1.5 text-slate-400 hover:bg-slate-100 hover:text-slate-600 dark:hover:bg-slate-800 cursor-pointer"
          >
            <X class="h-4 w-4" />
          </button>
        </div>
      </div>

      <!-- Scrollable Body -->
      <div class="flex-1 overflow-y-auto p-5 space-y-4">
        <!-- Target Summary Card -->
        <div class="rounded-xl border border-slate-200/80 bg-slate-50/70 px-4 py-3 dark:border-slate-800 dark:bg-slate-950/50">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2 min-w-0">
              <span class="rounded-md bg-indigo-100 px-1.5 py-0.5 text-[10px] font-semibold text-indigo-700 dark:bg-indigo-500/20 dark:text-indigo-300 shrink-0">
                {{
                  context
                    ? context.isDirectory
                      ? t("ai.typeDir")
                      : t("ai.typeFile")
                    : "..."
                }}
              </span>
              <span class="text-sm font-bold text-slate-900 dark:text-white truncate">
                {{ store.aiDiagnoseTarget.name }}
              </span>
            </div>
            <div class="flex items-center gap-2 text-xs font-bold tabular-nums text-slate-800 dark:text-slate-200 shrink-0">
              <span v-if="context">
                {{ formatBytes(context.physicalBytes) }}
              </span>
              <span
                v-else-if="store.aiDiagnoseTarget.knownBytes"
              >
                {{ formatBytes(store.aiDiagnoseTarget.knownBytes) }}
              </span>
              <span
                v-if="context?.fileCount"
                class="text-[11px] font-normal text-slate-400"
              >
                · {{ t("dashboard.filesUnit", { count: formatCount(context.fileCount) }) }}
              </span>
            </div>
          </div>
          <div class="mt-1 font-mono text-[11px] text-slate-500 dark:text-slate-400 break-all">
            {{ context?.redactedPath || store.aiDiagnoseTarget.path }}
          </div>
        </div>

        <!-- Privacy Accordion (Inspect Exact Metadata Sent) -->
        <div
          v-if="context"
          class="rounded-xl border border-emerald-200/80 bg-emerald-50/40 dark:border-emerald-900/50 dark:bg-emerald-950/20 overflow-hidden"
        >
          <div class="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5">
            <button
              type="button"
              @click="showPromptPreview = !showPromptPreview"
              class="flex items-center gap-2 text-left text-[11px] font-medium text-emerald-800 dark:text-emerald-300 cursor-pointer"
            >
              <ShieldCheck class="h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
              <span>{{ t("ai.privacyAccordionTitle") }}</span>
              <ChevronUp v-if="showPromptPreview" class="h-3.5 w-3.5 shrink-0" />
              <ChevronDown v-else class="h-3.5 w-3.5 shrink-0" />
            </button>

            <button
              type="button"
              @click="copyPromptToClipboard"
              class="inline-flex items-center gap-1 rounded-lg border border-emerald-300/80 bg-white px-2.5 py-1 text-[11px] font-semibold text-emerald-700 hover:bg-emerald-50 dark:border-emerald-800 dark:bg-slate-900 dark:text-emerald-300 dark:hover:bg-emerald-950/60 cursor-pointer shrink-0"
            >
              <Check v-if="copied" class="h-3 w-3" />
              <Copy v-else class="h-3 w-3" />
              <span>{{ t("ai.copyPromptBtn") }}</span>
            </button>
          </div>

          <div
            v-if="showPromptPreview"
            class="border-t border-emerald-200/70 bg-white/80 px-3.5 py-2.5 dark:border-emerald-900/50 dark:bg-slate-950/70"
          >
            <pre class="whitespace-pre-wrap break-all font-mono text-[11px] leading-relaxed text-slate-600 dark:text-slate-300">{{ context.promptText }}</pre>
          </div>
        </div>

        <!-- 1. Loading Context -->
        <div
          v-if="loadingContext"
          class="flex items-center justify-center gap-2.5 rounded-2xl border border-slate-200 py-12 text-xs text-slate-500 dark:border-slate-800 dark:text-slate-400"
        >
          <Loader2 class="h-4 w-4 animate-spin text-indigo-600" />
          <span>{{ t("ai.loadingContext") }}</span>
        </div>

        <!-- 2. Context Collection Error -->
        <div
          v-else-if="contextError"
          class="rounded-xl border border-rose-200 bg-rose-50 p-4 text-xs text-rose-700 dark:border-rose-900 dark:bg-rose-950/40 dark:text-rose-200"
        >
          {{ contextError }}
        </div>

        <!-- 3. No API Key Configured: Dual-Option Onboarding -->
        <div v-else-if="!store.aiConfigReady" class="space-y-3">
          <div class="text-xs font-semibold text-slate-700 dark:text-slate-200">
            {{ t("ai.noKeyTitle") }}
          </div>

          <div class="grid gap-3 sm:grid-cols-2">
            <!-- Option 1: Configure BYOK -->
            <div class="flex flex-col justify-between rounded-xl border border-indigo-200 bg-indigo-50/50 p-4 dark:border-indigo-900/60 dark:bg-indigo-950/25">
              <div>
                <div class="flex items-center gap-2 text-xs font-bold text-indigo-900 dark:text-indigo-200">
                  <KeyRound class="h-4 w-4 text-indigo-600 dark:text-indigo-400 shrink-0" />
                  <span>{{ t("ai.noKeyOption1Title") }}</span>
                </div>
                <p class="mt-2 text-[11px] leading-relaxed text-slate-600 dark:text-slate-300">
                  {{ t("ai.noKeyOption1Desc") }}
                </p>
              </div>
              <button
                type="button"
                @click="store.openAiConfig()"
                class="mt-4 inline-flex w-full items-center justify-center gap-1.5 rounded-xl bg-indigo-600 px-3.5 py-2 text-xs font-semibold text-white hover:bg-indigo-700 cursor-pointer"
              >
                <Settings class="h-3.5 w-3.5" />
                <span>{{ t("ai.noKeyOption1Btn") }}</span>
              </button>
            </div>

            <!-- Option 2: Zero-Key Prompt Copy -->
            <div class="flex flex-col justify-between rounded-xl border border-slate-200 bg-slate-50/70 p-4 dark:border-slate-800 dark:bg-slate-800/40">
              <div>
                <div class="flex items-center gap-2 text-xs font-bold text-slate-900 dark:text-white">
                  <Copy class="h-4 w-4 text-emerald-600 dark:text-emerald-400 shrink-0" />
                  <span>{{ t("ai.noKeyOption2Title") }}</span>
                </div>
                <p class="mt-2 text-[11px] leading-relaxed text-slate-600 dark:text-slate-300">
                  {{ t("ai.noKeyOption2Desc") }}
                </p>
              </div>
              <button
                type="button"
                @click="copyPromptToClipboard"
                class="mt-4 inline-flex w-full items-center justify-center gap-1.5 rounded-xl border border-slate-300 bg-white px-3.5 py-2 text-xs font-semibold text-slate-700 hover:bg-slate-100 dark:border-slate-700 dark:bg-slate-900 dark:text-slate-200 dark:hover:bg-slate-800 cursor-pointer"
              >
                <Check v-if="copied" class="h-3.5 w-3.5 text-emerald-600" />
                <Copy v-else class="h-3.5 w-3.5" />
                <span>{{ t("ai.copyPromptBtn") }}</span>
              </button>
            </div>
          </div>
        </div>

        <!-- 4. Running AI Diagnosis -->
        <div
          v-else-if="isDiagnosing"
          class="flex flex-col items-center justify-center rounded-2xl border border-indigo-100 bg-indigo-50/40 py-12 px-6 text-center dark:border-indigo-900/50 dark:bg-indigo-950/20"
        >
          <Loader2 class="h-7 w-7 animate-spin text-indigo-600 dark:text-indigo-400" />
          <div class="mt-3 text-sm font-semibold text-slate-900 dark:text-white">
            {{ t("ai.diagnosingTitle") }}
          </div>
          <div class="mt-1 text-xs text-slate-500 dark:text-slate-400">
            {{ t("ai.diagnosingSubtitle", { model: store.aiConfig.model }) }}
          </div>
        </div>

        <!-- 5. Diagnosis Error -->
        <div
          v-else-if="diagnoseError"
          class="rounded-2xl border border-rose-200 bg-rose-50/80 p-4 space-y-3 dark:border-rose-900/60 dark:bg-rose-950/30"
        >
          <div class="flex items-start gap-2.5 text-xs text-rose-800 dark:text-rose-200">
            <AlertTriangle class="h-4 w-4 shrink-0 mt-0.5 text-rose-600 dark:text-rose-400" />
            <span class="break-all leading-relaxed">{{ diagnoseError }}</span>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              @click="runDiagnosis()"
              class="inline-flex items-center gap-1.5 rounded-lg bg-rose-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-rose-700 cursor-pointer"
            >
              <RefreshCw class="h-3.5 w-3.5" />
              <span>{{ t("ai.retryBtn") }}</span>
            </button>
            <button
              type="button"
              @click="store.openAiConfig()"
              class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
            >
              <Settings class="h-3.5 w-3.5" />
              <span>{{ t("ai.configBtn") }}</span>
            </button>
            <button
              type="button"
              @click="copyPromptToClipboard"
              class="inline-flex items-center gap-1.5 rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
            >
              <Copy class="h-3.5 w-3.5" />
              <span>{{ t("ai.copyPromptBtn") }}</span>
            </button>
          </div>
        </div>

        <!-- 6. Structured AI Diagnosis Result -->
        <div v-else-if="result" class="space-y-3.5">
          <!-- Verdict Header Card -->
          <div
            class="rounded-2xl border p-4"
            :class="tierMeta.bannerClass"
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex flex-wrap items-center gap-2">
                <component :is="tierMeta.icon" class="h-5 w-5 shrink-0" :class="tierMeta.iconClass" />
                <span
                  class="inline-flex items-center rounded-full px-2.5 py-0.5 text-xs font-bold ring-1 ring-inset"
                  :class="tierMeta.badgeClass"
                >
                  {{ tierMeta.label }}
                </span>
                <span
                  class="rounded-full px-2 py-0.5 text-[11px] font-semibold"
                  :class="
                    result.canDeleteDirectly
                      ? 'bg-emerald-600 text-white'
                      : 'bg-slate-800 text-white dark:bg-slate-700'
                  "
                >
                  {{ result.canDeleteDirectly ? t("ai.canDeleteYes") : t("ai.canDeleteNo") }}
                </span>
              </div>
              <span class="text-[11px] font-medium text-slate-500 dark:text-slate-400">
                {{ confidenceLabel }}
              </span>
            </div>

            <div class="mt-2.5">
              <div class="text-[11px] font-medium text-slate-500 dark:text-slate-400">
                {{ t("ai.sectionIdentity") }}
              </div>
              <div class="mt-0.5 text-sm font-bold text-slate-900 dark:text-white">
                {{ result.identity }}
              </div>
            </div>
          </div>

          <!-- Plain-Language Explanation -->
          <div class="rounded-xl border border-sky-200/90 border-l-4 border-l-sky-500 bg-sky-50/70 p-4 dark:border-sky-900/60 dark:border-l-sky-400 dark:bg-sky-950/30">
            <div class="flex items-center gap-1.5 text-xs font-bold text-sky-900 dark:text-sky-200">
              <BookOpen class="h-4 w-4 shrink-0 text-sky-600 dark:text-sky-400" />
              <span>{{ t("ai.sectionExplanation") }}</span>
            </div>
            <p class="mt-2 text-[13px] leading-relaxed text-slate-800 dark:text-slate-100 whitespace-pre-line">
              {{ result.explanation }}
            </p>
          </div>

          <!-- Risks Callout -->
          <div
            v-if="result.risks && result.risks.trim().length > 0"
            class="rounded-xl border border-amber-200/80 bg-amber-50/70 p-4 dark:border-amber-900/50 dark:bg-amber-950/25"
          >
            <div class="flex items-center gap-1.5 text-xs font-bold text-amber-900 dark:text-amber-300">
              <AlertTriangle class="h-4 w-4 shrink-0" />
              <span>{{ t("ai.sectionRisks") }}</span>
            </div>
            <p class="mt-1.5 text-xs leading-relaxed text-amber-800 dark:text-amber-200 whitespace-pre-line">
              {{ result.risks }}
            </p>
          </div>

          <!-- Recommended Steps -->
          <div
            v-if="result.recommendedSteps && result.recommendedSteps.length > 0"
            class="rounded-xl border border-indigo-200/70 bg-indigo-50/40 p-4 dark:border-indigo-900/50 dark:bg-indigo-950/20"
          >
            <div class="text-xs font-bold text-indigo-900 dark:text-indigo-300">
              {{ t("ai.sectionSteps") }}
            </div>
            <ol class="mt-2 space-y-1.5 text-xs text-slate-700 dark:text-slate-200">
              <li
                v-for="(step, idx) in result.recommendedSteps"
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

          <!-- Model & Safety Disclaimer -->
          <div class="flex flex-wrap items-center justify-between gap-2 pt-1 text-[11px] text-slate-400">
            <span>{{ t("ai.disclaimer") }}</span>
            <span class="font-mono shrink-0">
              {{ t("ai.metaFooter", { model: result.modelUsed, ms: result.latencyMs }) }}
            </span>
          </div>
        </div>
      </div>

      <!-- Footer -->
      <div class="flex flex-wrap items-center justify-between gap-2 border-t border-slate-100 bg-slate-50/70 px-5 py-3.5 dark:border-slate-800 dark:bg-slate-900/50 shrink-0">
        <button
          type="button"
          @click="store.openPath(store.aiDiagnoseTarget.path)"
          class="inline-flex items-center gap-1.5 rounded-xl border border-slate-200 bg-white px-3.5 py-2 text-xs font-medium text-slate-700 hover:bg-slate-50 dark:border-slate-700 dark:bg-slate-800 dark:text-slate-200 cursor-pointer"
        >
          <FolderOpen class="h-3.5 w-3.5 text-indigo-500" />
          <span>
            {{ context?.isDirectory === false ? t("actions.locateFile") : t("actions.openFolder") }}
          </span>
        </button>

        <div class="flex items-center gap-2">
          <button
            v-if="store.aiConfigReady && context"
            type="button"
            :disabled="isDiagnosing"
            @click="runDiagnosis()"
            class="inline-flex items-center gap-1.5 rounded-xl border border-indigo-200 bg-indigo-50 px-3.5 py-2 text-xs font-semibold text-indigo-700 hover:bg-indigo-100 disabled:opacity-50 dark:border-indigo-500/30 dark:bg-indigo-500/15 dark:text-indigo-300 cursor-pointer"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': isDiagnosing }" />
            <span>{{ t("ai.rediagnoseBtn") }}</span>
          </button>
          <button
            type="button"
            @click="store.closeAiDiagnose()"
            class="rounded-xl bg-slate-900 px-4 py-2 text-xs font-semibold text-white hover:bg-slate-800 dark:bg-indigo-600 dark:hover:bg-indigo-700 cursor-pointer"
          >
            {{ t("actions.close") }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
