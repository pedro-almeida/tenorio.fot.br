/*
[PT-BR]: Leitor de página opcional usando somente a síntese de voz nativa do navegador, com seleção estrita de idioma.
[EN-GB]: Optional page reader using only the browser's native speech synthesis, with strict language matching.
[AI-CTX]:
@llm-context: Public-site speech reader at assets/js/page-speech.js, loaded by index.html.
@llm-invariant: Never sends text to a service or speaks with a voice from a different active language; falls back to visible text.
@llm-ui: Exposes short-block extraction, language-filtered voices, playback controls, and a live status callback.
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
    var synth = opts.synth || null;
    var Utterance = opts.Utterance || null;
    var getLanguage = opts.getLanguage || function () { return 'pt-BR'; };
    var onStatus = opts.onStatus || function () {};
    var onVoices = opts.onVoices || function () {};
    var onTranscript = opts.onTranscript || function () {};
    var voices = [];
    var selectedVoice = null;
    var queue = [];
    var current = null;
    var rate = 1;
    var stopped = true;
    var hasTranscript = false;

    function matchingVoices(lang) {
      var base = languageBase(lang);
      return voices.filter(function (voice) {
        return languageBase(voice.lang) === base;
      }).sort(function (a, b) {
        return Number(Boolean(b.localService)) - Number(Boolean(a.localService));
      });
    }

    function refreshVoices() {
      if (!synth || typeof synth.getVoices !== 'function') {
        voices = [];
      } else {
        voices = Array.prototype.slice.call(synth.getVoices() || []);
      }
      var matches = matchingVoices(getLanguage());
      if (!selectedVoice || matches.indexOf(selectedVoice) === -1) selectedVoice = matches[0] || null;
      onVoices(matches.slice(), selectedVoice);
      return matches.slice();
    }

    function advance() {
      if (stopped || !queue.length) {
        if (!stopped) {
          stopped = true;
          current = null;
          onStatus('finished');
        }
        return;
      }
      if (!synth || typeof synth.speak !== 'function' || !Utterance || !selectedVoice) {
        showFallback();
        return;
      }
      var text = queue.shift();
      var utterance = new Utterance(text);
      utterance.lang = getLanguage();
      utterance.voice = selectedVoice;
      utterance.rate = rate;
      current = utterance;
      utterance.onend = advance;
      utterance.onerror = function (event) {
        var interruption = event && (event.error === 'canceled' || event.error === 'interrupted');
        if (utterance._tenorioIntentionalCancel || utterance._tenorioPaused || current !== utterance || interruption) return;
        stopped = true;
        current = null;
        if (synth && typeof synth.cancel === 'function') synth.cancel();
        onStatus('error');
      };
      synth.speak(utterance);
      onStatus('speaking');
    }

    function showFallback() {
      var transcript = queue.join(' ').trim();
      queue = [];
      stopped = true;
      current = null;
      hasTranscript = Boolean(transcript);
      onTranscript(transcript);
      onStatus('fallback');
    }

    function speak(blocks) {
      stop(false);
      refreshVoices();
      queue = (Array.isArray(blocks) ? blocks : []).reduce(function (all, block) {
        return all.concat(splitBlock(block));
      }, []);
      if (!queue.length) {
        onTranscript('');
        onStatus('empty');
        return false;
      }
      if (!matchingVoices(getLanguage()).length || !synth || typeof synth.speak !== 'function' || !Utterance) {
        showFallback();
        return false;
      }
      onTranscript('');
      stopped = false;
      advance();
      return true;
    }

    function stop(announce) {
      if (current) current._tenorioIntentionalCancel = true;
      if (synth && typeof synth.cancel === 'function') synth.cancel();
      queue = [];
      current = null;
      stopped = true;
      hasTranscript = false;
      onTranscript('');
      if (announce !== false) onStatus('stopped');
    }

    function setRate(value) {
      var next = Number(value);
      if ([0.75, 1, 1.25, 1.5].indexOf(next) === -1) return false;
      rate = next;
      if (current) current.rate = rate;
      return true;
    }

    function setVoice(uri) {
      var matches = matchingVoices(getLanguage());
      selectedVoice = matches.filter(function (voice) { return voice.voiceURI === uri; })[0] || matches[0] || null;
    }

    function pause() {
      if (!stopped && current && synth && typeof synth.pause === 'function') {
        current._tenorioPaused = true;
        synth.pause();
        onStatus('paused');
      }
    }

    function resume() {
      if (!stopped && current && synth && typeof synth.resume === 'function') {
        current._tenorioPaused = false;
        synth.resume();
        onStatus('resumed');
      }
    }

    function languageChanged() {
      var shouldAnnounceStop = !stopped || hasTranscript;
      stop(false);
      selectedVoice = null;
      refreshVoices();
      if (shouldAnnounceStop) onStatus('stopped');
    }

    if (synth && typeof synth.addEventListener === 'function') {
      synth.addEventListener('voiceschanged', refreshVoices);
    } else if (synth) {
      synth.onvoiceschanged = refreshVoices;
    }
    if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
      window.addEventListener('languagechange', languageChanged);
      window.addEventListener('pagehide', function () { stop(false); });
    }
    refreshVoices();

    return {
      refreshVoices: refreshVoices,
      getMatchingVoices: matchingVoices,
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
