import { createI18n } from "vue-i18n";
import zhCN from "./zh-CN.json";
import enUS from "./en-US.json";

const savedLocale = localStorage.getItem("diskwise.locale") || "zh-CN";

export const i18n = createI18n({
  legacy: false,
  locale: savedLocale === "en-US" ? "en-US" : "zh-CN",
  fallbackLocale: "zh-CN",
  messages: {
    "zh-CN": zhCN,
    "en-US": enUS,
  },
});
