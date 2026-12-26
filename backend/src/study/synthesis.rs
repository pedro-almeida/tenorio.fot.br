/*
[PT-BR]: Motor mínimo e determinístico de síntese local de conhecimento do Svitlo (termos-chave, trechos citados, rascunhos de cartões e cobertura), sem IA externa e sem cópia de UI/marca de terceiros.
[EN-GB]: Minimal deterministic local knowledge synthesis engine for Svitlo (key terms, grounded excerpts, card drafts, and coverage), with zero external AI and no third-party branding or UI copying.
[AI-CTX]:
@llm-context: Local knowledge synthesis module at backend/src/study/synthesis.rs.
@llm-invariant: Uses strictly local deterministic text processing (uses_external_ai = false); enforces explicit notebook consent and blocks personal data.
@llm-workflow: Produces auditable StudySynthesisSnapshot records grounded in StudyNote titles, bodies, and explicit source references.
*/

use std::collections::{BTreeMap, BTreeSet};

use chrono::Utc;
use uuid::Uuid;

use crate::error::ApiError;
use crate::study::models::{
    LocalCardDraft, LocalSynthesisRequest, StudyCard, StudyNote, StudyNotebook,
    StudySynthesisSnapshot, SynthesisCoverage, SynthesisHighlight, SynthesisProvenance,
    SynthesisTerm,
};

pub const SVITLO_LOCAL_SYNTHESIS_ENGINE: &str = "svitlo-local-deterministic-v1";
const DEFAULT_MAX_HIGHLIGHTS: usize = 5;
const DEFAULT_MAX_CARD_DRAFTS: usize = 5;
const MAX_SYNTHESIS_ITEMS: usize = 20;
const MAX_KEY_TERMS: usize = 10;

fn is_stopword(token: &str) -> bool {
    matches!(
        token,
        // English
        "the" | "and" | "for" | "with" | "that" | "this" | "from" | "are" | "was" | "were"
            | "have" | "has" | "had" | "not" | "but" | "you" | "your" | "can" | "will" | "into"
            | "about" | "when" | "where" | "which" | "while" | "each" | "other" | "more" | "some"
            | "such" | "only" | "over" | "also" | "than" | "then" | "they" | "them" | "their"
            | "there" | "been" | "being" | "does" | "done" | "its"
            // Brazilian Portuguese
            | "para" | "com" | "que" | "uma" | "uns" | "umas" | "por" | "dos" | "das" | "nos"
            | "nas" | "como" | "mais" | "mas" | "sem" | "sobre" | "entre" | "onde" | "quando"
            | "qual" | "quais" | "este" | "esta" | "esse" | "essa" | "isso" | "isto" | "aquilo"
            | "sao" | "são" | "foi" | "era" | "ser" | "ter" | "tem" | "seu" | "sua" | "seus"
            | "suas" | "nao" | "não" | "pelo" | "pela" | "pelos" | "pelas" | "num" | "numa"
            | "ate" | "até" | "aos" | "mesmo" | "pode" | "podem"
    )
}

fn tokenize(text: &str) -> Vec<String> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .map(|part| part.trim().to_lowercase())
        .filter(|token| token.chars().count() >= 3 && !is_stopword(token))
        .collect()
}

fn extract_sentences(body: &str) -> Vec<String> {
    body.split(['.', '!', '?', '\n'])
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn synthesize_notebook_locally(
    notebook: &StudyNotebook,
    notes: &[StudyNote],
    cards: &[StudyCard],
    req: &LocalSynthesisRequest,
) -> Result<StudySynthesisSnapshot, ApiError> {
    if let Some(reason) = notebook.consent.synthesis_block_reason() {
        return Err(ApiError::Forbidden(reason.to_string()));
    }
    if notes.is_empty() {
        return Err(ApiError::BadRequest(
            "notebook has no notes to synthesize".to_string(),
        ));
    }

    let focus_query = req
        .focus_query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let focus_terms: BTreeSet<String> = focus_query
        .as_deref()
        .map(|q| tokenize(q).into_iter().collect())
        .unwrap_or_default();

    let max_highlights = req
        .max_highlights
        .unwrap_or(DEFAULT_MAX_HIGHLIGHTS)
        .clamp(1, MAX_SYNTHESIS_ITEMS);
    let max_card_drafts = req
        .max_card_drafts
        .unwrap_or(DEFAULT_MAX_CARD_DRAFTS)
        .clamp(1, MAX_SYNTHESIS_ITEMS);

    // 1. Key terms with deterministic occurrence counts and source note IDs
    let mut term_counts: BTreeMap<String, (usize, BTreeSet<Uuid>)> = BTreeMap::new();
    for note in notes {
        let mut combined = String::with_capacity(note.title.len() + note.body.len() + 1);
        combined.push_str(&note.title);
        combined.push(' ');
        combined.push_str(&note.body);
        for token in tokenize(&combined) {
            let entry = term_counts
                .entry(token)
                .or_insert_with(|| (0, BTreeSet::new()));
            entry.0 += 1;
            entry.1.insert(note.note_id);
        }
    }

    let mut ranked_terms: Vec<SynthesisTerm> = term_counts
        .into_iter()
        .map(|(term, (occurrences, note_ids))| SynthesisTerm {
            term,
            occurrences,
            note_ids: note_ids.into_iter().collect(),
        })
        .collect();
    ranked_terms.sort_by(|a, b| {
        b.occurrences
            .cmp(&a.occurrences)
            .then_with(|| a.term.cmp(&b.term))
    });
    ranked_terms.truncate(MAX_KEY_TERMS);

    let top_terms: BTreeSet<String> = ranked_terms.iter().map(|t| t.term.clone()).collect();

    // 2. Grounded sentence highlights ranked deterministically
    let mut scored_highlights: Vec<(usize, chrono::DateTime<Utc>, usize, SynthesisHighlight)> =
        Vec::new();
    for note in notes {
        let source_reference = note
            .source_reference
            .clone()
            .unwrap_or_else(|| notebook.source.reference.clone());
        let note_tags: BTreeSet<String> = note.tags.iter().map(|t| t.to_lowercase()).collect();

        for (sentence_idx, sentence) in extract_sentences(&note.body).into_iter().enumerate() {
            let sentence_tokens: BTreeSet<String> = tokenize(&sentence).into_iter().collect();
            let mut score = 0usize;
            let mut matched: BTreeSet<String> = BTreeSet::new();

            for token in &sentence_tokens {
                if focus_terms.contains(token) {
                    score += 10;
                    matched.insert(token.clone());
                } else if top_terms.contains(token) || note_tags.contains(token) {
                    score += 1;
                    matched.insert(token.clone());
                }
            }

            scored_highlights.push((
                score,
                note.created_at,
                sentence_idx,
                SynthesisHighlight {
                    note_id: note.note_id,
                    note_title: note.title.clone(),
                    source_reference: source_reference.clone(),
                    excerpt: sentence,
                    matched_terms: matched.into_iter().collect(),
                },
            ));
        }
    }

    scored_highlights.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let highlights: Vec<SynthesisHighlight> = scored_highlights
        .into_iter()
        .take(max_highlights)
        .map(|(_, _, _, h)| h)
        .collect();

    // 3. Coverage calculation & deterministic card drafts (prioritizing uncovered notes)
    let note_id_set: BTreeSet<Uuid> = notes.iter().map(|n| n.note_id).collect();
    let mut covered_note_ids: BTreeSet<Uuid> = BTreeSet::new();
    let mut linked_card_count = 0usize;
    for card in cards {
        if let Some(card_note_id) = card.note_id {
            if note_id_set.contains(&card_note_id) {
                linked_card_count += 1;
                covered_note_ids.insert(card_note_id);
            }
        }
    }

    let mut uncovered_note_ids: Vec<Uuid> = notes
        .iter()
        .filter(|n| !covered_note_ids.contains(&n.note_id))
        .map(|n| n.note_id)
        .collect();
    uncovered_note_ids.sort();

    let mut ordered_notes: Vec<&StudyNote> = notes.iter().collect();
    ordered_notes.sort_by_key(|n| {
        (
            covered_note_ids.contains(&n.note_id),
            n.created_at,
            n.note_id,
        )
    });

    let card_drafts: Vec<LocalCardDraft> = ordered_notes
        .into_iter()
        .take(max_card_drafts)
        .map(|note| {
            let back = extract_sentences(&note.body)
                .into_iter()
                .next()
                .unwrap_or_else(|| note.body.trim().to_string());
            LocalCardDraft {
                source_note_id: note.note_id,
                front: format!("Explain the key point of '{}'", note.title),
                back,
                tags: note.tags.clone(),
            }
        })
        .collect();

    let mut unique_tags: BTreeSet<String> = notebook.tags.iter().cloned().collect();
    for note in notes {
        for tag in &note.tags {
            unique_tags.insert(tag.clone());
        }
    }

    Ok(StudySynthesisSnapshot {
        synthesis_id: Uuid::new_v4(),
        notebook_id: notebook.notebook_id,
        focus_query,
        key_terms: ranked_terms,
        highlights,
        card_drafts,
        coverage: SynthesisCoverage {
            note_count: notes.len(),
            linked_card_count,
            uncovered_note_ids,
            unique_tags: unique_tags.into_iter().collect(),
        },
        provenance: SynthesisProvenance {
            notebook_id: notebook.notebook_id,
            source_origin: notebook.source.origin,
            source_reference: notebook.source.reference.clone(),
            consent_status: notebook.consent.status,
            consent_scope: notebook.consent.scope,
            uses_external_ai: false,
            engine: SVITLO_LOCAL_SYNTHESIS_ENGINE.to_string(),
        },
        created_at: Utc::now(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::study::models::{
        StudyConsentMetadata, StudyConsentScope, StudyConsentStatus, StudySourceMetadata,
        StudySourceOrigin,
    };

    fn sample_notebook(
        status: StudyConsentStatus,
        scope: StudyConsentScope,
        contains_personal_data: bool,
    ) -> StudyNotebook {
        let now = Utc::now();
        StudyNotebook {
            notebook_id: Uuid::new_v4(),
            title: "Synthetic Systems Notes".to_string(),
            description: "Local study notebook".to_string(),
            source: StudySourceMetadata {
                origin: StudySourceOrigin::AuthorOriginal,
                reference: "synthetic://notebook/systems-01".to_string(),
                license: Some("CC0-1.0".to_string()),
            },
            consent: StudyConsentMetadata {
                status,
                scope,
                contains_personal_data,
                recorded_at: now,
            },
            tags: vec!["rust".to_string()],
            created_by: None,
            created_at: now,
            updated_at: now,
        }
    }

    fn sample_notes(notebook_id: Uuid) -> Vec<StudyNote> {
        let now = Utc::now();
        vec![
            StudyNote {
                note_id: Uuid::new_v4(),
                notebook_id: Some(notebook_id),
                source_reference: Some("synthetic://note/ownership".to_string()),
                title: "Ownership Rules".to_string(),
                body: "Ownership guarantees memory safety without garbage collection. Borrowing enforces aliasing XOR mutability.".to_string(),
                tags: vec!["rust".to_string(), "memory".to_string()],
                created_at: now,
                updated_at: now,
            },
            StudyNote {
                note_id: Uuid::new_v4(),
                notebook_id: Some(notebook_id),
                source_reference: None,
                title: "Session Revocation".to_string(),
                body: "Opaque session tokens are hashed before storage. Revocation takes effect immediately on the server.".to_string(),
                tags: vec!["security".to_string()],
                created_at: now,
                updated_at: now,
            },
        ]
    }

    #[test]
    fn deterministic_local_synthesis_grounds_citations_and_tracks_coverage() {
        let notebook = sample_notebook(
            StudyConsentStatus::SelfAuthored,
            StudyConsentScope::LocalSynthesisAllowed,
            false,
        );
        let notes = sample_notes(notebook.notebook_id);
        let covered_note_id = notes[0].note_id;
        let uncovered_note_id = notes[1].note_id;
        let now = Utc::now();
        let cards = vec![StudyCard {
            card_id: Uuid::new_v4(),
            note_id: Some(covered_note_id),
            front: "What does ownership guarantee?".to_string(),
            back: "Memory safety.".to_string(),
            tags: vec!["rust".to_string()],
            stability_days: 1.0,
            difficulty: 5.0,
            reps: 0,
            lapses: 0,
            last_interval_days: 0,
            due_on: now.date_naive(),
            last_reviewed_at: None,
            created_at: now,
            updated_at: now,
        }];

        let snapshot = synthesize_notebook_locally(
            &notebook,
            &notes,
            &cards,
            &LocalSynthesisRequest {
                focus_query: Some("revocation session".to_string()),
                max_highlights: Some(2),
                max_card_drafts: Some(1),
            },
        )
        .expect("synthesis succeeds");

        assert!(!snapshot.provenance.uses_external_ai);
        assert_eq!(snapshot.provenance.engine, SVITLO_LOCAL_SYNTHESIS_ENGINE);
        assert_eq!(snapshot.coverage.note_count, 2);
        assert_eq!(snapshot.coverage.linked_card_count, 1);
        assert_eq!(
            snapshot.coverage.uncovered_note_ids,
            vec![uncovered_note_id]
        );
        assert_eq!(snapshot.highlights.len(), 2);
        assert_eq!(snapshot.highlights[0].note_id, uncovered_note_id);
        assert_eq!(
            snapshot.highlights[0].source_reference,
            "synthetic://notebook/systems-01"
        );
        assert_eq!(snapshot.card_drafts.len(), 1);
        assert_eq!(snapshot.card_drafts[0].source_note_id, uncovered_note_id);
    }

    #[test]
    fn synthesis_blocks_unconsented_revoked_limited_or_personal_data_notebooks() {
        let cases = [
            (
                StudyConsentStatus::PendingVerification,
                StudyConsentScope::LocalSynthesisAllowed,
                false,
            ),
            (
                StudyConsentStatus::Revoked,
                StudyConsentScope::LocalSynthesisAllowed,
                false,
            ),
            (
                StudyConsentStatus::ExplicitConsentRecorded,
                StudyConsentScope::LocalStudyOnly,
                false,
            ),
            (
                StudyConsentStatus::SelfAuthored,
                StudyConsentScope::LocalSynthesisAllowed,
                true,
            ),
        ];

        for (status, scope, personal) in cases {
            let notebook = sample_notebook(status, scope, personal);
            let notes = sample_notes(notebook.notebook_id);
            let err = synthesize_notebook_locally(
                &notebook,
                &notes,
                &[],
                &LocalSynthesisRequest::default(),
            )
            .expect_err("must block synthesis");
            assert!(matches!(err, ApiError::Forbidden(_)));
        }
    }

    #[test]
    fn synthesis_rejects_empty_notebook() {
        let notebook = sample_notebook(
            StudyConsentStatus::SelfAuthored,
            StudyConsentScope::LocalSynthesisAllowed,
            false,
        );
        let err =
            synthesize_notebook_locally(&notebook, &[], &[], &LocalSynthesisRequest::default())
                .expect_err("empty notebook rejected");
        assert!(matches!(err, ApiError::BadRequest(_)));
    }
}
