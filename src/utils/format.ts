import type { EvaluatedRule, RuleI18nText } from "@/types/diskwise";

export function formatBytes(bytes: number, decimals = 1): string {
  if (!Number.isFinite(bytes) || bytes === 0) return "0 B";
  const sign = bytes < 0 ? "-" : "";
  const abs = Math.abs(bytes);
  const k = 1024;
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(Math.floor(Math.log(abs) / Math.log(k)), units.length - 1);
  const value = abs / Math.pow(k, i);
  const d = i === 0 ? 0 : value >= 100 ? 0 : decimals;
  return `${sign}${value.toFixed(d)} ${units[i]}`;
}

export function formatCount(n: number): string {
  return new Intl.NumberFormat().format(n);
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms} ms`;
  const secs = ms / 1000;
  if (secs < 60) return `${secs.toFixed(1)} s`;
  const m = Math.floor(secs / 60);
  const s = Math.round(secs % 60);
  return `${m}m ${s}s`;
}

export function formatUnixDate(unixSecs: number): string {
  if (!unixSecs || unixSecs <= 0) return "-";
  const d = new Date(unixSecs * 1000);
  return d.toLocaleDateString(undefined, {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  });
}

export function formatIsoDateTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString(undefined, {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function getRuleCopy(rule: EvaluatedRule, locale: string): RuleI18nText {
  return (
    rule.i18n[locale] ??
    rule.i18n["zh-CN"] ??
    rule.i18n["en-US"] ?? {
      name: rule.id,
      summary: "",
      why_large: "",
      side_effect: null,
      guide_steps: [],
    }
  );
}
