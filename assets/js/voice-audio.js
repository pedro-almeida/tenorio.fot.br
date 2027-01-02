/*
[PT-BR]: Reprodução opcional de MP3 aprovado por manifesto, carregado somente após clique.
[EN-GB]: Optional approved-MP3 playback through a manifest loaded only after a click.
[AI-CTX]:
@llm-context: Lazy audio controller at assets/js/voice-audio.js for the homepage accessibility reader.
@llm-invariant: Never calls a TTS service; only plays same-origin approved MP3 paths after matching the frozen text hash.
@llm-ui: Keeps browser speech as the caller-provided fallback and supports stop, pause, resume, and language changes.
*/
(function (root, factory) {
  if (typeof module === 'object' && module.exports) {
    module.exports = factory();
  } else {
    root.TENORIO_VOICE_AUDIO = factory();
  }
}(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  'use strict';

  var MANIFEST_URL = 'assets/data/voice-manifest.json?v=20270101-1';
  var AUDIO_PREFIX = 'assets/audio/voice/';

  function normalizeText(text) {
    return String(text || '').normalize('NFC').replace(/\s+/g, ' ').trim();
  }

  function safeAudioPath(path) {
    return typeof path === 'string'
      && /^assets\/audio\/voice\/[A-Za-z0-9_-]+(?:\/[A-Za-z0-9_-]+)*\.mp3$/.test(path);
  }

  function sha256(text, cryptoApi) {
    if (!cryptoApi || !cryptoApi.subtle || typeof TextEncoder !== 'function') return Promise.resolve(null);
    return cryptoApi.subtle.digest('SHA-256', new TextEncoder().encode(text)).then(function (digest) {
      return Array.prototype.map.call(new Uint8Array(digest), function (byte) {
        return byte.toString(16).padStart(2, '0');
      }).join('');
    }).catch(function () { return null; });
  }

  function createController(options) {
    var opts = options || {};
    var fetcher = opts.fetch || (typeof fetch === 'function' ? fetch : null);
    var documentRef = opts.document || (typeof document !== 'undefined' ? document : null);
    var windowRef = opts.window || (typeof window !== 'undefined' ? window : null);
    var cryptoRef = opts.crypto || (windowRef && windowRef.crypto) || null;
    var getLanguage = opts.getLanguage || function () { return 'pt-BR'; };
    var onStatus = opts.onStatus || function () {};
    var onFallback = opts.onFallback || function () {};
    var manifestPromise = null;
    var audio = null;
    var token = 0;
    var active = false;
    var activeText = '';

    function loadManifest() {
      if (!manifestPromise) {
        if (!fetcher) return Promise.resolve(null);
        manifestPromise = fetcher(MANIFEST_URL, { credentials: 'same-origin' })
          .then(function (response) {
            if (!response || !response.ok) throw new Error('Voice manifest request failed.');
            return response.json();
          })
          .catch(function () {
            manifestPromise = null;
            return null;
          });
      }
      return manifestPromise;
    }

    function stop(announce) {
      token += 1;
      active = false;
      activeText = '';
      if (audio) {
        audio.pause();
        audio.removeAttribute('src');
        audio.load();
        audio = null;
      }
      if (announce !== false) onStatus('stopped');
    }

    function fallback(requestToken, text) {
      if (requestToken !== token || !active) return;
      active = false;
      activeText = '';
      if (audio) {
        audio.pause();
        audio.removeAttribute('src');
        audio.load();
        audio = null;
      }
      onFallback(text);
    }

    function play(sectionId, text) {
      stop(false);
      var requestToken = token;
      var normalized = normalizeText(text);
      active = true;
      activeText = text;
      if (!normalized || !fetcher || !documentRef || !documentRef.createElement) {
        fallback(requestToken, text);
        return;
      }

      Promise.all([loadManifest(), sha256(normalized, cryptoRef)]).then(function (values) {
        if (requestToken !== token || !active) return;
        var manifest = values[0];
        var digest = values[1];
        var lang = getLanguage();
        var entries = manifest && Array.isArray(manifest.entries) ? manifest.entries : [];
        var entry = entries.filter(function (candidate) {
          return candidate && candidate.id === sectionId && candidate.locale === lang;
        })[0];
        if (!entry || entry.status !== 'ready' || !digest || entry.textSha256 !== digest || !safeAudioPath(entry.audioPath)) {
          fallback(requestToken, text);
          return;
        }

        var url;
        try {
          url = new URL(entry.audioPath, windowRef && windowRef.location ? windowRef.location.href : undefined);
        } catch (_error) {
          fallback(requestToken, text);
          return;
        }
        if (!windowRef || url.origin !== windowRef.location.origin || url.pathname.indexOf('/' + AUDIO_PREFIX) === -1) {
          fallback(requestToken, text);
          return;
        }
        if (typeof entry.audioSha256 === 'string' && /^[a-f0-9]{64}$/i.test(entry.audioSha256)) {
          url.searchParams.set('v', entry.audioSha256.toLowerCase());
        }

        try {
          audio = documentRef.createElement('audio');
        } catch (_error) {
          fallback(requestToken, text);
          return;
        }
        audio.preload = 'none';
        audio.onended = function () {
          if (requestToken !== token || !active) return;
          active = false;
          activeText = '';
          audio = null;
          onStatus('finished');
        };
        audio.onerror = function () { fallback(requestToken, text); };
        var playback;
        try {
          audio.src = url.href;
          playback = audio.play();
        } catch (_error) {
          fallback(requestToken, text);
          return;
        }
        if (playback && typeof playback.then === 'function') {
          playback.then(function () {
            if (requestToken === token && active) onStatus('speaking');
          }).catch(function () { fallback(requestToken, text); });
        } else {
          onStatus('speaking');
        }
      });
    }

    function pause() {
      if (active && audio) {
        audio.pause();
        onStatus('paused');
        return true;
      }
      return false;
    }

    function resume() {
      if (active && audio) {
        var playback;
        try {
          playback = audio.play();
        } catch (_error) {
          fallback(token, activeText);
          return true;
        }
        if (playback && typeof playback.then === 'function') {
          playback.then(function () { if (active) onStatus('resumed'); })
            .catch(function () { fallback(token, activeText); });
        } else {
          onStatus('resumed');
        }
        return true;
      }
      return false;
    }

    if (windowRef && typeof windowRef.addEventListener === 'function') {
      windowRef.addEventListener('languagechange', function () { stop(false); });
      windowRef.addEventListener('pagehide', function () { stop(false); });
    }

    return {
      play: play,
      pause: pause,
      resume: resume,
      stop: stop,
      isActive: function () { return active; },
      loadManifest: loadManifest
    };
  }

  return {
    normalizeText: normalizeText,
    safeAudioPath: safeAudioPath,
    createController: createController
  };
}));
