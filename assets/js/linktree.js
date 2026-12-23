/*
[PT-BR]: Regras e guardrails da página simples estilo Linktree (Completo e Premium apenas, gates desligados e preço de manutenção pendente).
[EN-GB]: Rules and self-edit guardrails for the Linktree-style profile page (Completo and Premium only, gates OFF, maintenance price pending).
[AI-CTX]:
@llm-context: Standalone module at assets/js/linktree.js powering linktree.html and automated tests.
@llm-invariant: publicEnabled=false, selfEditEnabled=false, maintenancePriceBrl=null; never allows javascript: URLs, oversized inputs, missing photo auth, or sensitive fields.
@llm-ui: Zero innerHTML; safe DOM rendering only.
*/
(function () {
  'use strict';

  var LINKTREE_CONFIG = {
    publicEnabled: false,
    selfEditEnabled: false,
    eligiblePackages: ['completo', 'premium'],
    maintenancePriceBrl: null,
    maintenanceStatus: 'PENDING_PEDRO_APPROVAL'
  };

  function isPackageEligibleForLinktree(packageCode) {
    var code = String(packageCode || '').trim().toLowerCase();
    return LINKTREE_CONFIG.eligiblePackages.indexOf(code) !== -1;
  }

  function isSafeHttpsUrl(rawUrl) {
    var val = String(rawUrl || '').trim();
    if (!val || val.length > 300) return false;
    return /^https:\/\/[^\s]+$/i.test(val);
  }

  function canPublishClientLinktree(profile, config) {
    var cfg = config || LINKTREE_CONFIG;
    if (!cfg.publicEnabled) return false;
    if (!profile || typeof profile !== 'object') return false;
    if (!isPackageEligibleForLinktree(profile.packageCode)) return false;
    if (profile.contractPublicPageAuthorized !== true) return false;
    if (profile.photoAuthorized !== true) return false;
    return true;
  }

  function validateSelfEditDraft(draft) {
    var errors = [];
    if (!draft || typeof draft !== 'object') {
      return { valid: false, errors: ['invalid_draft'] };
    }
    var name = String(draft.name || '').trim();
    var role = String(draft.role || '').trim();
    if (!name || name.length > 80) errors.push('invalid_name');
    if (!role || role.length > 100) errors.push('invalid_role');
    if (draft.photoAuthorized !== true) errors.push('photo_authorization_required');
    if (draft.cpf || draft.rg || draft.birthDate || draft.password) {
      errors.push('sensitive_fields_forbidden');
    }
    if (draft.contactUrl && !isSafeHttpsUrl(draft.contactUrl)) {
      errors.push('invalid_contact_url');
    }
    var links = Array.isArray(draft.links) ? draft.links : [];
    if (links.length > 8) errors.push('too_many_links');
    for (var i = 0; i < links.length; i += 1) {
      var ln = links[i];
      if (!ln || !String(ln.label || '').trim() || String(ln.label).length > 60 || !isSafeHttpsUrl(ln.url)) {
        errors.push('invalid_link_' + i);
      }
    }
    return { valid: errors.length === 0, errors: errors };
  }

  var api = {
    LINKTREE_CONFIG: LINKTREE_CONFIG,
    isPackageEligibleForLinktree: isPackageEligibleForLinktree,
    isSafeHttpsUrl: isSafeHttpsUrl,
    canPublishClientLinktree: canPublishClientLinktree,
    validateSelfEditDraft: validateSelfEditDraft
  };

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = api;
  }
  if (typeof window !== 'undefined') {
    window.TENORIO_LINKTREE = api;
  }
})();
