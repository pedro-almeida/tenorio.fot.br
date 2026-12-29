/*
[PT-BR]: Seletor de idioma cliente-side (pt-BR, en-GB, uk, it, es) com persistência em localStorage e atualização de lang, título e alt.
[EN-GB]: Client-side language switcher (pt-BR, en-GB, uk, it, es) persisting choice in localStorage and updating lang, title, and alt text.
[AI-CTX]:
@llm-context: Vanilla JS i18n controller at assets/js/i18n.js loaded with defer in index.html and linktree.html.
@llm-invariant: Zero innerHTML; zero window.location.href; persists only non-sensitive UI preference tenorio_lang.
@llm-ui: Applies data-i18n, data-i18n-placeholder, data-i18n-alt, and data-i18n-aria-label attributes cleanly.
*/
(function () {
  'use strict';

  var STORAGE_KEY = 'tenorio_lang';
  var SUPPORTED = ['pt-BR', 'en-GB', 'uk', 'it', 'es'];

  function normalizeLang(raw) {
    var val = String(raw || '').trim();
    var lower = val.toLowerCase();
    if (SUPPORTED.indexOf(val) !== -1) return val;
    if (lower === 'en' || lower.indexOf('en-') === 0) return 'en-GB';
    if (lower === 'uk' || lower === 'ua' || lower.indexOf('uk-') === 0) return 'uk';
    if (lower === 'it' || lower.indexOf('it-') === 0) return 'it';
    if (lower === 'es' || lower.indexOf('es-') === 0) return 'es';
    if (lower === 'pt' || lower.indexOf('pt-') === 0) return 'pt-BR';
    return 'pt-BR';
  }

  function getDictionary(langCode, data) {
    var safeLang = normalizeLang(langCode);
    var source = data || (typeof window !== 'undefined' ? window.TENORIO_I18N_DATA : null);
    if (!source || !source.translations) return null;
    return source.translations[safeLang] || source.translations['pt-BR'] || null;
  }

  function t(key, langCode, data) {
    var dict = getDictionary(langCode || readLanguagePreference(), data);
    if (!dict || !key) return '';
    return dict[key] || '';
  }

  function applyLanguage(langCode, data, doc) {
    var safeLang = normalizeLang(langCode);
    var rootDoc = doc || (typeof document !== 'undefined' ? document : null);
    var dict = getDictionary(safeLang, data);
    if (!rootDoc || !dict) return safeLang;

    if (rootDoc.documentElement) {
      rootDoc.documentElement.lang = safeLang;
    }
    var titleEl = rootDoc.querySelector && rootDoc.querySelector('title[data-i18n]');
    var titleKey = (titleEl && titleEl.getAttribute('data-i18n')) || 'meta.title';
    if (dict[titleKey]) {
      rootDoc.title = dict[titleKey];
    }
    var metaDesc = rootDoc.querySelector && rootDoc.querySelector('meta[name="description"]');
    var descKey = (metaDesc && metaDesc.getAttribute('data-i18n-content')) || 'meta.description';
    if (metaDesc && dict[descKey]) {
      metaDesc.setAttribute('content', dict[descKey]);
    }

    if (rootDoc.querySelectorAll) {
      rootDoc.querySelectorAll('[data-i18n]').forEach(function (el) {
        var key = el.getAttribute('data-i18n');
        if (key && dict[key]) el.textContent = dict[key];
      });
      rootDoc.querySelectorAll('[data-i18n-alt]').forEach(function (el) {
        var key = el.getAttribute('data-i18n-alt');
        if (key && dict[key]) el.setAttribute('alt', dict[key]);
      });
      rootDoc.querySelectorAll('[data-i18n-placeholder]').forEach(function (el) {
        var key = el.getAttribute('data-i18n-placeholder');
        if (key && dict[key]) el.setAttribute('placeholder', dict[key]);
      });
      rootDoc.querySelectorAll('[data-i18n-aria-label]').forEach(function (el) {
        var key = el.getAttribute('data-i18n-aria-label');
        if (key && dict[key]) el.setAttribute('aria-label', dict[key]);
      });
      if (dict['packages.extraLabel']) {
        rootDoc.querySelectorAll('[data-catalog-extra-label]').forEach(function (el) {
          el.textContent = dict['packages.extraLabel'];
        });
      }
    }

    if (typeof window !== 'undefined' && typeof window.dispatchEvent === 'function' && typeof CustomEvent === 'function') {
      try {
        window.dispatchEvent(new CustomEvent('languagechange', { detail: { lang: safeLang } }));
      } catch (_err) {
        // Ignore CustomEvent issues in restricted environments.
      }
    }
    return safeLang;
  }

  function saveLanguagePreference(langCode, storage) {
    var safeLang = normalizeLang(langCode);
    var store = storage || (typeof localStorage !== 'undefined' ? localStorage : null);
    if (store && typeof store.setItem === 'function') {
      try {
        store.setItem(STORAGE_KEY, safeLang);
      } catch (_err) {
        // Ignore storage errors in private browsing.
      }
    }
    return safeLang;
  }

  function mapLangPrefix(raw) {
    var val = String(raw || '').trim();
    if (!val) return '';
    var lower = val.toLowerCase();
    if (SUPPORTED.indexOf(val) !== -1) return val;
    if (lower === 'en' || lower.indexOf('en-') === 0) return 'en-GB';
    if (lower === 'uk' || lower === 'ua' || lower.indexOf('uk-') === 0 || lower.indexOf('ua-') === 0) return 'uk';
    if (lower === 'it' || lower.indexOf('it-') === 0) return 'it';
    if (lower === 'es' || lower.indexOf('es-') === 0) return 'es';
    if (lower === 'pt' || lower.indexOf('pt-') === 0) return 'pt-BR';
    return '';
  }

  function detectBrowserLanguage(nav) {
    var sourceNav = nav || (typeof navigator !== 'undefined' ? navigator : null);
    if (!sourceNav) return 'pt-BR';
    var list = Array.isArray(sourceNav.languages) && sourceNav.languages.length
      ? sourceNav.languages
      : (sourceNav.language ? [sourceNav.language] : []);
    for (var i = 0; i < list.length; i += 1) {
      var mapped = mapLangPrefix(list[i]);
      if (mapped) return mapped;
    }
    return 'pt-BR';
  }

  function readLanguagePreference(storage, nav) {
    var store = storage || (typeof localStorage !== 'undefined' ? localStorage : null);
    if (store && typeof store.getItem === 'function') {
      try {
        var saved = store.getItem(STORAGE_KEY);
        if (saved && mapLangPrefix(saved)) {
          return normalizeLang(saved);
        }
      } catch (_err) {
        // Ignore storage errors in private browsing.
      }
    }
    return detectBrowserLanguage(nav);
  }

  function setLanguage(langCode, data, doc, storage) {
    var chosen = saveLanguagePreference(langCode, storage);
    return applyLanguage(chosen, data, doc);
  }

  var api = {
    STORAGE_KEY: STORAGE_KEY,
    SUPPORTED: SUPPORTED,
    normalizeLang: normalizeLang,
    detectBrowserLanguage: detectBrowserLanguage,
    getDictionary: getDictionary,
    t: t,
    applyLanguage: applyLanguage,
    saveLanguagePreference: saveLanguagePreference,
    readLanguagePreference: readLanguagePreference,
    getCurrentLanguage: readLanguagePreference,
    setLanguage: setLanguage
  };

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = api;
  }
  if (typeof window !== 'undefined') {
    window.TENORIO_I18N = api;
    document.addEventListener('DOMContentLoaded', function () {
      var select = document.getElementById('site-lang');
      var current = readLanguagePreference();
      applyLanguage(current);
      if (select) {
        select.value = current;
        select.addEventListener('change', function () {
          setLanguage(select.value);
        });
      }
    });
  }
})();
