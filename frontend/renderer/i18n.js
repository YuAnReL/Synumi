"use strict";

(() => {
  const messages = window.synumiMessages;
  const languages = Object.freeze({
    en: "English", "zh-CN": "简体中文", "zh-TW": "繁體中文",
  });
  let locale = "en";
  const text = (key) => messages[locale][key] ?? messages.en[key] ?? "";

  function supported(tag) {
    try {
      const { language, script, region } = new Intl.Locale(tag);
      if (language === "zh") {
        const traditional = script ? script === "Hant" : ["TW", "HK", "MO"].includes(region);
        return traditional ? "zh-TW" : "zh-CN";
      }
      if (Object.hasOwn(languages, language)) return language;
    } catch (error) {
      if (!(error instanceof RangeError)) throw error;
    }
    return undefined;
  }

  function use(preference) {
    const next = Object.hasOwn(languages, preference) ? preference :
      navigator.languages.map(supported).find(Boolean) ?? "en";
    if (document.documentElement.lang === next && locale === next) return;
    locale = next;
    document.documentElement.lang = locale;
    for (const element of document.querySelectorAll("[data-i18n]")) {
      element.textContent = text(element.dataset.i18n);
    }
    for (const attribute of ["aria-label", "title", "placeholder", "alt"]) {
      const marker = `data-i18n-${attribute}`;
      for (const element of document.querySelectorAll(`[${marker}]`)) {
        element.setAttribute(attribute, text(element.getAttribute(marker)));
      }
    }
  }

  function documentSummary(doc) {
    if (!doc) return "";
    if (doc.status === "unavailable") return text("documentRawOnly");
    const partial = doc.status === "partial";
    const parts = [text(partial ? "documentPartial" : "documentParsed"), doc.format.toUpperCase(),
      text("documentCount_" + doc.format).replace("{count}", doc.count)];
    if (partial && doc.missing_pages?.length) parts.push(text("documentMissingPages"), doc.missing_pages.join(", "));
    if (partial && doc.format === "docx") parts.push(text("documentMissingWord"));
    if (partial && doc.format === "xlsx") parts.push(text("documentMissingExcel"));
    return parts.join(" · ");
  }

  window.synumiLocale = Object.freeze({ use, text, languages, documentSummary });
})();
