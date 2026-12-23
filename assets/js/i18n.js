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
    return SUPPORTED.indexOf(val) !== -1 ? val : 'pt-BR';
  }

  function applyLanguage(langCode, data, doc) {
    var safeLang = normalizeLang(langCode);
    var rootDoc = doc || (typeof document !== 'undefined' ? document : null);
    var source = data || (typeof window !== 'undefined' ? window.TENORIO_I18N_DATA : null);
    if (!rootDoc || !source || !source.translations) return safeLang;
    var dict = source.translations[safeLang] || source.translations['pt-BR'];
    if (!dict) return safeLang;

    if (rootDoc.documentElement) {
      rootDoc.documentElement.lang = safeLang;
    }
    if (dict['meta.title']) {
      rootDoc.title = dict['meta.title'];
    }
    var metaDesc = rootDoc.querySelector && rootDoc.querySelector('meta[name="description"]');
    if (metaDesc && dict['meta.description']) {
      metaDesc.setAttribute('content', dict['meta.description']);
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

  function readLanguagePreference(storage) {
    var store = storage || (typeof localStorage !== 'undefined' ? localStorage : null);
    if (!store || typeof store.getItem !== 'function') return 'pt-BR';
    try {
      return normalizeLang(store.getItem(STORAGE_KEY));
    } catch (_err) {
      return 'pt-BR';
    }
  }

  var api = {
    STORAGE_KEY: STORAGE_KEY,
    SUPPORTED: SUPPORTED,
    normalizeLang: normalizeLang,
    applyLanguage: applyLanguage,
    saveLanguagePreference: saveLanguagePreference,
    readLanguagePreference: readLanguagePreference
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
          var chosen = saveLanguagePreference(select.value);
          applyLanguage(chosen);
        });
      }
    });
  }
})();
