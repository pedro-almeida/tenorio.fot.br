<!--
[PT-BR]: Processo de aprovação, geração, validação, QA e reversão dos áudios pré-gerados.
[EN-GB]: Approval, generation, validation, QA, and rollback process for pre-generated audio.
[AI-CTX]:
@llm-context: Operational notes for the frozen voice manifest and optional homepage MP3 playback.
@llm-invariant: No voice, provider, paid service, or audio generation is approved by this document; get Pedro's explicit approval before any cost or recording.
@llm-workflow: Follow this sequence before changing pending entries to ready.
-->

# Pre-generated voice audio

No MP3 or generation cost was created for this change. All current entries are `pending`; browser `speechSynthesis` is disabled and pending/failed entries fail cleanly with a literal UI notice and readable text transcript.

1. Get Pedro's explicit approval **before recording, selecting a voice, using a provider, or incurring any cost**. Confirm permitted provider, voice, locales, usage rights, and budget in that approval. Until then, keep `voice`, `provider`, `audioPath`, and `audioSha256` null.
2. Generate each approved section recording outside the browser, only with the approved voice/provider and approved text. Do not add a TTS API, key, credential, or generation request to the site.
3. Store approved files under `assets/audio/voice/<locale>/<section-id>.mp3` (for example `assets/audio/voice/pt-BR/inicio.mp3`). Do not add an audio file before approval.
4. Update the matching manifest entry to `ready`, set its approved `voice` and `provider`, then compute `audioSha256` from the exact MP3 bytes. If source copy changes, review the text and run `node scripts/check-voice-manifest.mjs --refresh-text-hashes`; this updates source refs/text hashes while preserving audio metadata, so re-record approved audio when a ready entry's text changed.
5. Run `node scripts/check-voice-manifest.mjs` and the public accessibility tests. Manually check each approved locale/section on desktop and mobile: first click fetches the manifest/audio only on demand, MP3 starts if ready, pause/resume/stop work, changing language stops playback, and pending/network/audio failures fail cleanly with a literal UI notice and text transcript (no synthetic browser voice).
6. Roll back by restoring the affected entries to `pending` with all audio/voice/provider fields null and removing their MP3 files. To disable the feature entirely, remove the `voice-audio.js` script include; the accessibility panel remains available with clean text fallback.
