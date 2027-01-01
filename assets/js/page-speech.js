/*
[PT-BR]: Controlador de texto e leitura de acessibilidade sem síntese de voz do navegador (somente áudio MP3 aprovado).
[EN-GB]: Accessibility text-extraction and fallback controller with no browser speech synthesis (approved MP3 audio only).
[AI-CTX]:
@llm-context: Public-site speech helper at assets/js/page-speech.js, loaded by index.html.
@llm-invariant: Never uses synthetic browser speech or sends text to a service; fails cleanly to visible text transcript and status callback.
@llm-ui: Exposes short-block extraction, no-op playback controls for non-MP3 fallback, and a live status callback.
*/
(function (root, factory) {
  if (typeof module === 'object' && module.exports) {
    module.exports = factory();
  } else {
    root.TENORIO_PAGE_SPEECH = factory();
  }
}(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  'use strict';

  function languageBase(lang) {
    return String(lang || '').toLowerCase().split('-')[0];
  }

  function splitBlock(text, limit) {
    var clean = String(text || '').replace(/\s+/g, ' ').trim();
    if (!clean) return [];
    var max = limit || 280;
    if (clean.length <= max) return [clean];
    var parts = [];
    while (clean.length > max) {
      var boundary = clean.lastIndexOf(' ', max);
      if (boundary < Math.floor(max * 0.6)) boundary = max;
      parts.push(clean.slice(0, boundary).trim());
      clean = clean.slice(boundary).trim();
    }
    if (clean) parts.push(clean);
    return parts;
  }

  function collectText(rootElement, lang) {
    if (!rootElement || typeof rootElement.querySelectorAll !== 'function') return [];
    var activeBase = languageBase(lang);
    var selector = 'h1,h2,h3,h4,h5,h6,p,li,img[alt],img[data-speech-alt]';
    return Array.prototype.slice.call(rootElement.querySelectorAll(selector)).reduce(function (blocks, el) {
      if (el.hidden || el.closest('[hidden],[aria-hidden="true"],nav,header,footer,.a11y-panel,.a11y-fab-group,.a11y-backdrop')) return blocks;
      var explicitLang = el.closest('[lang]');
      var blockBase = languageBase(explicitLang ? explicitLang.getAttribute('lang') : lang);
      if (blockBase && activeBase && blockBase !== activeBase) return blocks;
      var text = el.tagName === 'IMG'
        ? (el.getAttribute('alt') || el.getAttribute('data-speech-alt') || '')
        : (el.textContent || '');
      return blocks.concat(splitBlock(text));
    }, []);
  }

  function createController(options) {
    var opts = options || {};
    var onStatus = opts.onStatus || function () {};
    var onVoices = opts.onVoices || function () {};
    var onTranscript = opts.onTranscript || function () {};
    var queue = [];
    var rate = 1;
    var hasTranscript = false;

    function matchingVoices() {
      return [];
    }

    function refreshVoices() {
      onVoices([], null);
      return [];
    }

    function showFallback() {
      var transcript = queue.join(' ').trim();
      queue = [];
      hasTranscript = Boolean(transcript);
      onTranscript(transcript);
      onStatus('fallback');
    }

    function speak(blocks) {
      stop(false);
      queue = (Array.isArray(blocks) ? blocks : []).reduce(function (all, block) {
        return all.concat(splitBlock(block));
      }, []);
      if (!queue.length) {
        onTranscript('');
        onStatus('empty');
        return false;
      }
      showFallback();
      return false;
    }

    function stop(announce) {
      queue = [];
      hasTranscript = false;
      onTranscript('');
      if (announce !== false) onStatus('stopped');
    }

    function setRate(value) {
      var next = Number(value);
      if ([0.75, 1, 1.25, 1.5].indexOf(next) === -1) return false;
      rate = next;
      return true;
    }

    function setVoice() {
      return false;
    }

    function pause() {}

    function resume() {}

    function languageChanged() {
      var shouldAnnounceStop = hasTranscript;
      stop(false);
      refreshVoices();
      if (shouldAnnounceStop) onStatus('stopped');
    }

    if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
      window.addEventListener('languagechange', languageChanged);
      window.addEventListener('pagehide', function () { stop(false); });
    }
    refreshVoices();

    return {
      refreshVoices: refreshVoices,
      getMatchingVoices: matchingVoices,
      getRate: function () { return rate; },
      speak: speak,
      pause: pause,
      resume: resume,
      stop: stop,
      setRate: setRate,
      setVoice: setVoice,
      languageChanged: languageChanged
    };
  }

  return {
    languageBase: languageBase,
    splitBlock: splitBlock,
    collectText: collectText,
    createController: createController
  };
}));
