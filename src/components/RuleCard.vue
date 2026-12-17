<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import {
  AlertTriangle,
  ArrowRightLeft,
  Check,
  ChevronDown,
  ChevronUp,
  ExternalLink,
  FolderOpen,
  Info,
  Lock,
  ShieldAlert,
  ShieldCheck,
} from "@lucide/vue";
import type { EvaluatedRule } from "@/types/diskwise";
import { formatBytes, formatCount, getRuleCopy } from "@/utils/format";

const props = defineProps<{
  rule: EvaluatedRule;
  checked: boolean;
}>();

const emit = defineEmits<{
  (e: "toggle", rule: EvaluatedRule): void;
  (e: "open-path", path: string): void;
  (e: "launch-cleanmgr"): void;
  (e: "open-storage"): void;
  (e: "open-apps"): void;
  (e: "deep-clean-upgrade"): void;
  (e: "relaunch-admin"): void;
  (e: "migrate-oem", rule: EvaluatedRule): void;
  (e: "goto-toolbox", subTab: "system" | "personal"): void;
}>();

const { t, locale } = useI18n();
const expanded = ref(false);

const copy = computed(() => getRuleCopy(props.rule, locale.value));
const isDeletable = computed(
  () => props.rule.tier === "safe" || props.rule.tier === "rebuildable"
);
const canToggle = computed(
  () => isDeletable.value && !props.rule.preflightLocked
);

const lockBadgeText = computed(() => {
  const codes = new Set(
    props.rule.findings
      .filter((f) => f.severity === "block")
      .map((f) => f.code)
  );
  if (codes.has("reboot_pending") || codes.has("upgrade_pending_reboot")) {
    return t("cleanup.lockedRebootBadge");
  }
  if (codes.has("process_running")) {
    return t("cleanup.lockedProcessBadge");
  }
  if (codes.has("require_admin")) {
    return t("cleanup.lockedAdminBadge");
  }
  return t("cleanup.lockedBadge");
});

const hasFailedBtWsTarget = computed(() =>
  props.rule.targets.some((tgt) => {
    const up = tgt.path.toUpperCase();
    return up.endsWith("$WINDOWS.~BT") || up.endsWith("$WINDOWS.~WS");
  })
);

const tierBadgeClass = computed(() => {
  switch (props.rule.tier) {
    case "safe":
      return "bg-emerald-50 text-emerald-700 ring-emerald-600/20 dark:bg-emerald-500/15 dark:text-emerald-300 dark:ring-emerald-400/25";
    case "rebuildable":
      return "bg-amber-50 text-amber-700 ring-amber-600/20 dark:bg-amber-500/15 dark:text-amber-300 dark:ring-amber-400/25";
    case "guided":
      return "bg-orange-50 text-orange-700 ring-orange-600/20 dark:bg-orange-500/15 dark:text-orange-300 dark:ring-orange-400/25";
    case "protected":
      return "bg-rose-50 text-rose-700 ring-rose-600/20 dark:bg-rose-500/15 dark:text-rose-300 dark:ring-rose-400/25";
  }
});

const borderAccentClass = computed(() => {
  if (props.checked && canToggle.value) {
    return "border-emerald-400/80 dark:border-emerald-500/60 bg-emerald-50/20 dark:bg-emerald-950/10";
  }
  if (props.rule.preflightLocked) {
    return "border-slate-200 dark:border-slate-800 bg-slate-50/60 dark:bg-slate-900/40";
  }
  return "border-slate-200/90 dark:border-slate-800 bg-white dark:bg-slate-900/80 hover:border-slate-300 dark:hover:border-slate-700";
});

function findingText(f: EvaluatedRule["findings"][number]) {
  return locale.value === "en-US" ? f.messageEn : f.messageZh;
}
</script>

<template>
  <div
    class="rounded-xl border p-4 transition-all shadow-xs"
    :class="borderAccentClass"
  >
    <div class="flex items-start gap-3.5">
      <!-- Selection checkbox or lock indicator -->
      <div class="pt-0.5 shrink-0">
        <button
          v-if="isDeletable"
          type="button"
          :disabled="!canToggle"
          @click="emit('toggle', rule)"
          class="flex h-5 w-5 items-center justify-center rounded-md border transition-colors cursor-pointer disabled:cursor-not-allowed"
          :class="
            !canToggle
              ? 'border-slate-300 bg-slate-100 text-slate-400 dark:border-slate-700 dark:bg-slate-800'
              : checked
                ? 'border-emerald-600 bg-emerald-600 text-white'
                : 'border-slate-300 bg-white hover:border-emerald-500 dark:border-slate-600 dark:bg-slate-900'
          "
        >
          <Lock v-if="rule.preflightLocked" class="h-3 w-3" />
          <Check v-else-if="checked" class="h-3.5 w-3.5 stroke-[2.8]" />
        </button>

        <div
          v-else-if="rule.tier === 'guided'"
          class="flex h-5 w-5 items-center justify-center rounded-md bg-orange-100 text-orange-600 dark:bg-orange-500/20 dark:text-orange-300"
          :title="t('cleanup.deleteDisabledBadge')"
        >
          <ShieldCheck class="h-3.5 w-3.5" />
        </div>

        <div
          v-else
          class="flex h-5 w-5 items-center justify-center rounded-md bg-rose-100 text-rose-600 dark:bg-rose-500/20 dark:text-rose-300"
          :title="t('cleanup.redlineBadge')"
        >
          <ShieldAlert class="h-3.5 w-3.5" />
        </div>
      </div>

      <!-- Content -->
      <div class="min-w-0 flex-1">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex flex-wrap items-center gap-2 min-w-0">
            <h3 class="text-sm font-semibold text-slate-900 dark:text-slate-100 leading-snug">
              {{ copy.name }}
            </h3>
            <span
              class="inline-flex items-center rounded-full px-2 py-0.5 text-[11px] font-medium ring-1 ring-inset"
              :class="tierBadgeClass"
            >
              {{ t(`tiers.${rule.tier}`) }}
            </span>
            <span
              v-if="rule.preflightLocked"
              class="inline-flex items-center gap-1 rounded-full bg-rose-50 px-2 py-0.5 text-[11px] font-medium text-rose-700 ring-1 ring-inset ring-rose-600/20 dark:bg-rose-500/15 dark:text-rose-300"
            >
              <Lock class="h-3 w-3" />
              {{ lockBadgeText }}
            </span>
            <span
              v-else-if="rule.tier === 'guided'"
              class="inline-flex items-center rounded-full bg-slate-100 px-2 py-0.5 text-[11px] text-slate-600 dark:bg-slate-800 dark:text-slate-400"
            >
              {{ t("cleanup.deleteDisabledBadge") }}
            </span>
            <span
              v-else-if="rule.tier === 'protected'"
              class="inline-flex items-center rounded-full bg-slate-100 px-2 py-0.5 text-[11px] text-slate-600 dark:bg-slate-800 dark:text-slate-400"
            >
              {{ t("cleanup.redlineBadge") }}
            </span>
          </div>

          <div class="text-right shrink-0">
            <div class="text-base font-bold tabular-nums text-slate-900 dark:text-white">
              {{ formatBytes(rule.totalPhysicalBytes) }}
            </div>
            <div class="text-[11px] text-slate-500 dark:text-slate-400 tabular-nums">
              {{ t("dashboard.filesUnit", { count: formatCount(rule.totalFiles) }) }}
            </div>
          </div>
        </div>

        <p class="mt-1 text-xs text-slate-600 dark:text-slate-300 leading-relaxed">
          {{ copy.summary }}
        </p>

        <!-- Why large explanation -->
        <p class="mt-1.5 text-xs text-slate-500 dark:text-slate-400 leading-relaxed">
          <span class="font-medium text-slate-700 dark:text-slate-300">
            {{ t("cleanup.whyLarge") }}：
          </span>
          {{ copy.why_large }}
        </p>

        <!-- Side effect callout (for rebuildable / guided / protected) -->
        <div
          v-if="copy.side_effect"
          class="mt-2.5 flex items-start gap-2 rounded-lg px-3 py-2 text-xs leading-relaxed"
          :class="
            rule.tier === 'protected'
              ? 'bg-rose-50/80 text-rose-800 dark:bg-rose-950/40 dark:text-rose-200'
              : 'bg-amber-50/90 text-amber-900 dark:bg-amber-950/35 dark:text-amber-200'
          "
        >
          <AlertTriangle class="h-3.5 w-3.5 mt-0.5 shrink-0" />
          <div>
            <span class="font-semibold">{{ t("cleanup.sideEffect") }}：</span>
            {{ copy.side_effect }}
          </div>
        </div>

        <!-- Pre-flight findings badges -->
        <div v-if="rule.findings.length > 0" class="mt-2.5 space-y-1.5">
          <div
            v-for="(f, idx) in rule.findings"
            :key="idx"
            class="flex items-start gap-2 rounded-lg px-2.5 py-1.5 text-xs"
            :class="
              f.severity === 'block'
                ? 'bg-rose-50 text-rose-700 border border-rose-200/70 dark:bg-rose-950/40 dark:text-rose-300 dark:border-rose-800/60'
                : f.severity === 'warning'
                  ? 'bg-amber-50 text-amber-800 border border-amber-200/70 dark:bg-amber-950/35 dark:text-amber-300 dark:border-amber-800/60'
                  : 'bg-sky-50/80 text-sky-800 border border-sky-200/60 dark:bg-sky-950/30 dark:text-sky-300 dark:border-sky-800/50'
            "
          >
            <Lock v-if="f.severity === 'block'" class="h-3.5 w-3.5 mt-0.5 shrink-0" />
            <AlertTriangle
              v-else-if="f.severity === 'warning'"
              class="h-3.5 w-3.5 mt-0.5 shrink-0"
            />
            <Info v-else class="h-3.5 w-3.5 mt-0.5 shrink-0" />
            <div class="flex flex-wrap flex-1 items-center justify-between gap-2">
              <span>{{ findingText(f) }}</span>
              <button
                v-if="f.code === 'require_admin'"
                type="button"
                @click="emit('relaunch-admin')"
                class="inline-flex shrink-0 items-center gap-1 rounded-md bg-rose-600 px-2.5 py-1 text-[11px] font-semibold text-white hover:bg-rose-700 transition-colors cursor-pointer"
              >
                <ShieldCheck class="h-3 w-3" />
                {{ t("actions.relaunchAsAdmin") }}
              </button>
            </div>
          </div>
        </div>

        <!-- Guided cleanup / migration steps -->
        <div
          v-if="copy.guide_steps && copy.guide_steps.length > 0"
          class="mt-3 rounded-lg border border-orange-200/80 bg-orange-50/60 p-3 dark:border-orange-900/50 dark:bg-orange-950/20"
        >
          <div class="text-xs font-semibold text-orange-800 dark:text-orange-300 mb-1.5">
            {{ t("cleanup.guideTitle") }}
          </div>
          <ol class="list-decimal list-inside space-y-1 text-xs text-slate-700 dark:text-slate-300">
            <li v-for="(step, i) in copy.guide_steps" :key="i" class="leading-relaxed">
              {{ step }}
            </li>
          </ol>
          <div v-if="rule.id === 'win.upgrade_remnants'" class="mt-3 flex flex-wrap items-center gap-2">
            <button
              v-if="hasFailedBtWsTarget && !rule.preflightLocked"
              type="button"
              @click="emit('deep-clean-upgrade')"
              class="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 shadow-xs transition-colors cursor-pointer"
            >
              <ShieldCheck class="h-3.5 w-3.5" />
              {{ t("actions.deepCleanUpgrade") }}
            </button>
            <button
              type="button"
              @click="emit('launch-cleanmgr')"
              class="inline-flex items-center gap-1.5 rounded-lg bg-orange-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-orange-700 transition-colors cursor-pointer"
            >
              <ExternalLink class="h-3.5 w-3.5" />
              {{ t("actions.openCleanmgr") }}
            </button>
            <button
              type="button"
              @click="emit('open-storage')"
              class="inline-flex items-center gap-1.5 rounded-lg border border-orange-300 bg-white px-3 py-1.5 text-xs font-medium text-orange-800 hover:bg-orange-50 dark:border-orange-800 dark:bg-slate-900 dark:text-orange-300 transition-colors cursor-pointer"
            >
              <ExternalLink class="h-3.5 w-3.5" />
              {{ t("actions.openStorageSettings") }}
            </button>
          </div>
          <div
            v-if="rule.id === 'win.windowsapps_guided' || rule.id === 'gaming.xbox_games_guided'"
            class="mt-3"
          >
            <button
              type="button"
              @click="emit('open-apps')"
              class="inline-flex items-center gap-1.5 rounded-lg bg-orange-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-orange-700 transition-colors cursor-pointer"
            >
              <ExternalLink class="h-3.5 w-3.5" />
              {{ t("actions.openAppsSettings") }}
            </button>
          </div>
          <div
            v-if="rule.id === 'oem.driver_backups_guided'"
            class="mt-3 flex flex-wrap items-center gap-2"
          >
            <button
              type="button"
              @click="emit('migrate-oem', rule)"
              class="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 shadow-xs transition-colors cursor-pointer"
            >
              <ArrowRightLeft class="h-3.5 w-3.5" />
              {{ t("actions.moveOemSafeBtn") }}
            </button>
          </div>
          <div v-if="rule.id === 'win.hiberfil'" class="mt-3">
            <button
              type="button"
              @click="emit('goto-toolbox', 'system')"
              class="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-indigo-700 transition-colors cursor-pointer"
            >
              <ArrowRightLeft class="h-3.5 w-3.5" />
              {{ t("actions.gotoSystemSlim") }}
            </button>
          </div>
        </div>

        <!-- Quick Toolbox actions for Protected items that have safe native relocators -->
        <div
          v-if="rule.id === 'win.pagefile_redline' || rule.id === 'user.shell_folders_redline'"
          class="mt-2.5"
        >
          <button
            v-if="rule.id === 'win.pagefile_redline'"
            type="button"
            @click="emit('goto-toolbox', 'system')"
            class="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-indigo-700 transition-colors cursor-pointer"
          >
            <ArrowRightLeft class="h-3.5 w-3.5" />
            {{ t("actions.gotoSystemSlim") }}
          </button>
          <button
            v-else
            type="button"
            @click="emit('goto-toolbox', 'personal')"
            class="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 transition-colors cursor-pointer"
          >
            <ArrowRightLeft class="h-3.5 w-3.5" />
            {{ t("actions.gotoPersonalMigrate") }}
          </button>
        </div>

        <!-- Footer: matched paths expander + open primary folder -->
        <div class="mt-3 flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-slate-100 dark:border-slate-800/80">
          <button
            type="button"
            @click="expanded = !expanded"
            class="inline-flex items-center gap-1 text-xs font-medium text-slate-500 hover:text-slate-800 dark:text-slate-400 dark:hover:text-slate-200 cursor-pointer"
          >
            <ChevronUp v-if="expanded" class="h-3.5 w-3.5" />
            <ChevronDown v-else class="h-3.5 w-3.5" />
            {{ t("cleanup.matchedPaths", { count: rule.targets.length }) }}
          </button>

          <button
            v-if="rule.targets.length > 0"
            type="button"
            @click="emit('open-path', rule.targets[0].path)"
            class="inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs font-medium text-indigo-600 hover:bg-indigo-50 dark:text-indigo-400 dark:hover:bg-indigo-950/50 transition-colors cursor-pointer"
          >
            <FolderOpen class="h-3.5 w-3.5" />
            {{ t("actions.openFolder") }}
          </button>
        </div>

        <!-- Expanded target paths list -->
        <div
          v-if="expanded"
          class="mt-2 space-y-1.5 rounded-lg bg-slate-50 p-2.5 dark:bg-slate-950/70"
        >
          <div
            v-for="target in rule.targets"
            :key="target.path"
            class="flex items-center justify-between gap-3 text-xs"
          >
            <div class="min-w-0 flex-1 truncate font-mono text-[11px] text-slate-600 dark:text-slate-400" :title="target.path">
              {{ target.path }}
            </div>
            <div class="flex items-center gap-2 shrink-0">
              <span class="font-medium tabular-nums text-slate-700 dark:text-slate-300">
                {{ formatBytes(target.physicalBytes) }}
              </span>
              <button
                type="button"
                @click="emit('open-path', target.path)"
                class="rounded p-1 text-slate-400 hover:bg-slate-200/70 hover:text-slate-700 dark:hover:bg-slate-800 dark:hover:text-slate-200 cursor-pointer"
                :title="t('actions.openFolder')"
              >
                <FolderOpen class="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
