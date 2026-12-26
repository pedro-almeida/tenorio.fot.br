/*
[PT-BR]: Motor determinístico local de fragmentação (chunks com página/timestamp e hash SHA-256), citações verificáveis, Diálogo ancorado, Quiz e roteiros de jobs de áudio de estudo do Svitlo.
[EN-GB]: Deterministic local engine for source chunking (page/timestamp + SHA-256 hash), verifiable citations, grounded Diálogo, Quiz generation/grading, and study-audio job scripts in Svitlo.
[AI-CTX]:
@llm-context: Grounded citation and Bancada engine at backend/src/study/grounding.rs.
@llm-invariant: Zero external AI calls; every citation includes source_id, chunk_id, chunk_index, page_number or timestamp_ms, and verifiable SHA-256 content_hash.
@llm-workflow: Powers Svitlo Acervo ingestion, Diálogo retrieval, Quiz generation/scoring, and StudyAudioJob script creation.
*/

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::ApiError;
use crate::study::models::{
    AudioJobFormat, AudioJobStatus, CitationRecord, CreateAudioJobRequest, CreateQuizRequest,
    DialogMode, QuizQuestion, QuizQuestionResult, StudyAudioJob, StudyDialogTurn, StudyNote,
    StudyNotebook, StudyQuiz, StudySource, StudySourceChunk, StudySourceKind, SubmitQuizResponse,
};

pub const SVITLO_GROUNDED_DIALOG_ENGINE: &str = "svitlo-local-grounded-v1";
const MAX_CHUNK_CHARS: usize = 420;
const DEFAULT_MAX_CITATIONS: usize = 4;
const MAX_CITATIONS_LIMIT: usize = 12;
const DEFAULT_MAX_QUIZ_QUESTIONS: usize = 4;
const MAX_QUIZ_QUESTIONS: usize = 10;

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn compute_chunk_hash(
    source_id: Uuid,
    chunk_index: i32,
    page_number: Option<i32>,
    timestamp_ms: Option<i64>,
    content: &str,
) -> String {
    let locator = match (page_number, timestamp_ms) {
        (Some(p), Some(ts)) => format!("p:{p}|ts:{ts}"),
        (Some(p), None) => format!("p:{p}"),
        (None, Some(ts)) => format!("ts:{ts}"),
        (None, None) => "none".to_string(),
    };
    sha256_hex(&format!(
        "{source_id}|{chunk_index}|{locator}|{}",
        content.trim()
    ))
}

fn parse_leading_locator(raw: &str) -> (Option<i32>, Option<i64>, String) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some((tag, after)) = rest.split_once(']') {
            let tag_clean = tag.trim().to_ascii_lowercase();
            // [p.12] / [p. 12] / [page 12] / [pag 12]
            for prefix in ["p.", "p ", "page ", "pag ", "pag."] {
                if let Some(num_part) = tag_clean.strip_prefix(prefix) {
                    if let Ok(page) = num_part.trim().parse::<i32>() {
                        if page >= 1 {
                            let body = after.trim();
                            if !body.is_empty() {
                                return (Some(page), None, body.to_string());
                            }
                        }
                    }
                }
            }
            // [MM:SS] or [HH:MM:SS]
            let parts: Vec<&str> = tag_clean.split(':').collect();
            if parts.len() == 2 || parts.len() == 3 {
                if let Ok(nums) = parts
                    .iter()
                    .map(|p| p.trim().parse::<i64>())
                    .collect::<Result<Vec<_>, _>>()
                {
                    let total_secs = if nums.len() == 2 {
                        nums[0].saturating_mul(60).saturating_add(nums[1])
                    } else {
                        nums[0]
                            .saturating_mul(3600)
                            .saturating_add(nums[1].saturating_mul(60))
                            .saturating_add(nums[2])
                    };
                    if total_secs >= 0 {
                        let body = after.trim();
                        if !body.is_empty() {
                            return (
                                None,
                                Some(total_secs.saturating_mul(1000)),
                                body.to_string(),
                            );
                        }
                    }
                }
            }
        }
    }
    (None, None, trimmed.to_string())
}

fn split_long_block(text: &str) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.chars().count() <= MAX_CHUNK_CHARS {
        return vec![trimmed.to_string()];
    }
    let mut chunks = Vec::new();
    let mut current = String::new();
    for sentence in trimmed.split_inclusive(['.', '!', '?']) {
        let seg = sentence.trim();
        if seg.is_empty() {
            continue;
        }
        if !current.is_empty()
            && current.chars().count() + seg.chars().count() + 1 > MAX_CHUNK_CHARS
        {
            chunks.push(current.trim().to_string());
            current.clear();
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(seg);
    }
    if !current.trim().is_empty() {
        chunks.push(current.trim().to_string());
    }
    if chunks.is_empty() {
        chunks.push(trimmed.to_string());
    }
    chunks
}

pub fn chunk_source_content(
    source_id: Uuid,
    notebook_id: Uuid,
    kind: StudySourceKind,
    content: &str,
    now: DateTime<Utc>,
) -> Vec<StudySourceChunk> {
    let is_time_based = matches!(
        kind,
        StudySourceKind::Transcript | StudySourceKind::AudioTranscript
    );

    let raw_blocks: Vec<&str> = if is_time_based {
        content
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect()
    } else {
        let paragraphs: Vec<&str> = content
            .split("\n\n")
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        if paragraphs.len() > 1 {
            paragraphs
        } else {
            content
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect()
        }
    };

    let mut chunks = Vec::new();
    let mut chunk_index: i32 = 0;
    for block in raw_blocks {
        let (parsed_page, parsed_ts, cleaned) = parse_leading_locator(block);
        for piece in split_long_block(&cleaned) {
            let (page_number, timestamp_ms) = match (parsed_page, parsed_ts) {
                (Some(p), ts) => (Some(p), ts),
                (None, Some(ts)) => (None, Some(ts)),
                (None, None) => {
                    if is_time_based {
                        (None, Some(i64::from(chunk_index) * 30_000))
                    } else {
                        (Some((chunk_index / 2) + 1), None)
                    }
                }
            };
            let content_hash =
                compute_chunk_hash(source_id, chunk_index, page_number, timestamp_ms, &piece);
            chunks.push(StudySourceChunk {
                chunk_id: Uuid::new_v4(),
                source_id,
                notebook_id,
                chunk_index,
                content: piece,
                page_number,
                timestamp_ms,
                content_hash,
                created_at: now,
            });
            chunk_index += 1;
        }
    }

    chunks
}

fn is_stopword(token: &str) -> bool {
    matches!(
        token,
        "the"
            | "and"
            | "for"
            | "with"
            | "that"
            | "this"
            | "from"
            | "are"
            | "was"
            | "were"
            | "have"
            | "has"
            | "not"
            | "but"
            | "you"
            | "can"
            | "will"
            | "into"
            | "para"
            | "com"
            | "que"
            | "uma"
            | "uns"
            | "umas"
            | "por"
            | "dos"
            | "das"
            | "nos"
            | "nas"
            | "como"
            | "mais"
            | "mas"
            | "sem"
            | "sobre"
            | "entre"
            | "onde"
            | "quando"
            | "qual"
            | "quais"
            | "este"
            | "esta"
            | "esse"
            | "essa"
            | "isso"
            | "isto"
            | "sao"
            | "são"
            | "foi"
            | "ser"
            | "ter"
            | "tem"
            | "seu"
            | "sua"
            | "nao"
            | "não"
            | "pelo"
            | "pela"
            | "pode"
            | "podem"
    )
}

pub fn tokenize_terms(text: &str) -> Vec<String> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .map(|part| part.trim().to_lowercase())
        .filter(|t| t.chars().count() >= 3 && !is_stopword(t))
        .collect()
}

pub fn build_citation_record(source: &StudySource, chunk: &StudySourceChunk) -> CitationRecord {
    let excerpt = if chunk.content.chars().count() > 220 {
        let short: String = chunk.content.chars().take(217).collect();
        format!("{short}...")
    } else {
        chunk.content.clone()
    };
    CitationRecord {
        citation_id: Uuid::new_v4(),
        source_id: source.source_id,
        source_title: source.title.clone(),
        source_reference: source.reference.clone(),
        chunk_id: chunk.chunk_id,
        chunk_index: chunk.chunk_index,
        page_number: chunk.page_number,
        timestamp_ms: chunk.timestamp_ms,
        content_hash: chunk.content_hash.clone(),
        excerpt,
    }
}

pub fn format_citation_locator(citation: &CitationRecord) -> String {
    if let Some(page) = citation.page_number {
        format!("p. {page}")
    } else if let Some(ts) = citation.timestamp_ms {
        let total_secs = ts / 1000;
        let mins = total_secs / 60;
        let secs = total_secs % 60;
        format!("{mins:02}:{secs:02}")
    } else {
        format!("chunk #{}", citation.chunk_index)
    }
}

pub fn select_grounded_citations(
    question: &str,
    sources: &[StudySource],
    chunks: &[StudySourceChunk],
    max_citations: Option<usize>,
) -> Vec<CitationRecord> {
    let source_map: HashMap<Uuid, &StudySource> =
        sources.iter().map(|s| (s.source_id, s)).collect();
    let q_terms: BTreeSet<String> = tokenize_terms(question).into_iter().collect();
    let q_lower = question.trim().to_lowercase();
    let limit = max_citations
        .unwrap_or(DEFAULT_MAX_CITATIONS)
        .clamp(1, MAX_CITATIONS_LIMIT);

    let mut scored: Vec<(usize, &StudySource, &StudySourceChunk)> = Vec::new();
    for chunk in chunks {
        let Some(source) = source_map.get(&chunk.source_id).copied() else {
            continue;
        };
        let chunk_terms: BTreeSet<String> = tokenize_terms(&chunk.content).into_iter().collect();
        let title_terms: BTreeSet<String> = tokenize_terms(&source.title).into_iter().collect();

        let mut score = 0usize;
        for term in &q_terms {
            if chunk_terms.contains(term) {
                score += 4;
            }
            if title_terms.contains(term) {
                score += 2;
            }
        }
        if !q_lower.is_empty() && chunk.content.to_lowercase().contains(&q_lower) {
            score += 8;
        }
        scored.push((score, source, chunk));
    }

    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.created_at.cmp(&b.1.created_at))
            .then_with(|| a.2.chunk_index.cmp(&b.2.chunk_index))
    });

    let matched: Vec<_> = scored.iter().filter(|(score, _, _)| *score > 0).collect();
    let chosen: Vec<_> = if !matched.is_empty() {
        matched.into_iter().take(limit).collect()
    } else {
        scored.iter().take(limit.min(2)).collect()
    };

    chosen
        .into_iter()
        .map(|(_, source, chunk)| build_citation_record(source, chunk))
        .collect()
}

pub fn build_local_dialog_turn(
    notebook_id: Uuid,
    question: &str,
    sources: &[StudySource],
    chunks: &[StudySourceChunk],
    max_citations: Option<usize>,
) -> Result<StudyDialogTurn, ApiError> {
    let q_trimmed = question.trim();
    if q_trimmed.is_empty() {
        return Err(ApiError::BadRequest(
            "dialog question must not be empty".to_string(),
        ));
    }
    if sources.is_empty() || chunks.is_empty() {
        return Err(ApiError::BadRequest(
            "notebook has no consented sources to answer from".to_string(),
        ));
    }

    let citations = select_grounded_citations(q_trimmed, sources, chunks, max_citations);
    let mut answer_lines = Vec::new();
    answer_lines.push(format!(
        "Resposta ancorada nas fontes consentidas do caderno para: \"{q_trimmed}\"."
    ));
    for (idx, citation) in citations.iter().enumerate() {
        let locator = format_citation_locator(citation);
        let short_hash: String = citation.content_hash.chars().take(12).collect();
        answer_lines.push(format!(
            "[{}] {} ({}, hash {}): {}",
            idx + 1,
            citation.source_title,
            locator,
            short_hash,
            citation.excerpt
        ));
    }

    Ok(StudyDialogTurn {
        turn_id: Uuid::new_v4(),
        notebook_id,
        question: q_trimmed.to_string(),
        answer: answer_lines.join("\n"),
        citations,
        mode: DialogMode::LocalGrounded,
        uses_external_ai: false,
        engine: SVITLO_GROUNDED_DIALOG_ENGINE.to_string(),
        created_at: Utc::now(),
    })
}

pub fn generate_quiz_locally(
    notebook: &StudyNotebook,
    sources: &[StudySource],
    chunks: &[StudySourceChunk],
    notes: &[StudyNote],
    req: &CreateQuizRequest,
) -> Result<StudyQuiz, ApiError> {
    let source_map: HashMap<Uuid, &StudySource> =
        sources.iter().map(|s| (s.source_id, s)).collect();
    let max_q = req
        .max_questions
        .unwrap_or(DEFAULT_MAX_QUIZ_QUESTIONS)
        .clamp(1, MAX_QUIZ_QUESTIONS);

    // Build candidate items: (topic_label, statement, Option<CitationRecord>)
    let mut items: Vec<(String, String, Option<CitationRecord>)> = Vec::new();
    for chunk in chunks {
        if let Some(source) = source_map.get(&chunk.source_id).copied() {
            let first_sentence = chunk
                .content
                .split(['.', '!', '?'])
                .map(str::trim)
                .find(|s| !s.is_empty())
                .unwrap_or(chunk.content.trim())
                .to_string();
            let citation = build_citation_record(source, chunk);
            let label = format!("{} ({})", source.title, format_citation_locator(&citation));
            items.push((label, first_sentence, Some(citation)));
        }
    }
    for note in notes {
        let first_sentence = note
            .body
            .split(['.', '!', '?'])
            .map(str::trim)
            .find(|s| !s.is_empty())
            .unwrap_or(note.body.trim())
            .to_string();
        items.push((note.title.clone(), first_sentence, None));
    }

    if items.is_empty() {
        return Err(ApiError::BadRequest(
            "notebook needs at least one consented source or note to generate a quiz".to_string(),
        ));
    }

    let fallback_distractors = [
        "Nenhuma das fontes consentidas sustenta esta afirmação.",
        "O conteúdo depende exclusivamente de envio não autorizado para nuvem externa.",
        "O conceito aplica-se apenas a dados pessoais de terceiros sem registro.",
    ];

    let total_q = items.len().min(max_q);
    let mut questions = Vec::with_capacity(total_q);
    for idx in 0..total_q {
        let (ref label, ref correct_text, ref citation) = items[idx];
        let mut distractors: Vec<String> = Vec::new();
        for (other_idx, (_, other_text, _)) in items.iter().enumerate() {
            if other_idx != idx && other_text != correct_text && !distractors.contains(other_text) {
                distractors.push(other_text.clone());
                if distractors.len() == 3 {
                    break;
                }
            }
        }
        for fb in fallback_distractors {
            if distractors.len() == 3 {
                break;
            }
            if fb != correct_text && !distractors.iter().any(|d| d == fb) {
                distractors.push(fb.to_string());
            }
        }

        let correct_option_index = idx % 4;
        let mut options = Vec::with_capacity(4);
        let mut d_iter = distractors.into_iter();
        for slot in 0..4 {
            if slot == correct_option_index {
                options.push(correct_text.clone());
            } else if let Some(d) = d_iter.next() {
                options.push(d);
            }
        }

        let explanation = match citation {
            Some(c) => format!(
                "Confirmado em {} ({}, hash {}).",
                c.source_title,
                format_citation_locator(c),
                c.content_hash.chars().take(12).collect::<String>()
            ),
            None => format!("Confirmado na nota '{}'.", label),
        };

        questions.push(QuizQuestion {
            question_id: Uuid::new_v4(),
            prompt: format!("Qual afirmação corresponde fielmente a '{label}'?"),
            options,
            correct_option_index,
            explanation,
            citation: citation.clone(),
        });
    }

    let now = Utc::now();
    let title = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("Quiz — {}", notebook.title));

    Ok(StudyQuiz {
        quiz_id: Uuid::new_v4(),
        notebook_id: notebook.notebook_id,
        title,
        questions,
        last_score: None,
        last_total: None,
        attempts_count: 0,
        created_at: now,
        updated_at: now,
    })
}

pub fn grade_quiz(quiz: &StudyQuiz, answers: &[usize]) -> Result<SubmitQuizResponse, ApiError> {
    if answers.len() != quiz.questions.len() {
        return Err(ApiError::BadRequest(format!(
            "expected {} answers, received {}",
            quiz.questions.len(),
            answers.len()
        )));
    }
    let mut score: i32 = 0;
    let mut results = Vec::with_capacity(quiz.questions.len());
    for (question, &selected_index) in quiz.questions.iter().zip(answers.iter()) {
        if selected_index >= question.options.len() {
            return Err(ApiError::BadRequest(format!(
                "answer index {selected_index} out of bounds for question '{}'",
                question.question_id
            )));
        }
        let is_correct = selected_index == question.correct_option_index;
        if is_correct {
            score += 1;
        }
        results.push(QuizQuestionResult {
            question_id: question.question_id,
            selected_index,
            correct_option_index: question.correct_option_index,
            is_correct,
            explanation: question.explanation.clone(),
            citation: question.citation.clone(),
        });
    }

    Ok(SubmitQuizResponse {
        quiz_id: quiz.quiz_id,
        score,
        total: quiz.questions.len() as i32,
        attempts_count: quiz.attempts_count + 1,
        results,
    })
}

pub fn build_study_audio_job_locally(
    notebook: &StudyNotebook,
    sources: &[StudySource],
    chunks: &[StudySourceChunk],
    notes: &[StudyNote],
    req: &CreateAudioJobRequest,
) -> Result<StudyAudioJob, ApiError> {
    let source_map: HashMap<Uuid, &StudySource> =
        sources.iter().map(|s| (s.source_id, s)).collect();
    if chunks.is_empty() && notes.is_empty() {
        return Err(ApiError::BadRequest(
            "notebook needs at least one consented source or note to build a study-audio job"
                .to_string(),
        ));
    }

    let citations: Vec<CitationRecord> = chunks
        .iter()
        .filter_map(|c| {
            source_map
                .get(&c.source_id)
                .map(|s| build_citation_record(s, c))
        })
        .take(6)
        .collect();

    let language = req
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("pt-BR")
        .to_string();

    let title = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            format!(
                "Áudio de Estudo ({}) — {}",
                req.format.as_str(),
                notebook.title
            )
        });

    let mut lines = Vec::new();
    match req.format {
        AudioJobFormat::Briefing => {
            lines.push(format!(
                "[NARRADOR] Resumo auditivo local do caderno '{}'. Todas as falas são ancoradas nas fontes consentidas.",
                notebook.title
            ));
            for (idx, c) in citations.iter().enumerate() {
                lines.push(format!(
                    "[PONTO {} · {} · {}] {}",
                    idx + 1,
                    c.source_title,
                    format_citation_locator(c),
                    c.excerpt
                ));
            }
            for note in notes.iter().take(3) {
                lines.push(format!("[NOTA · {}] {}", note.title, note.body));
            }
        }
        AudioJobFormat::DialogueDuo => {
            lines.push(format!(
                "[VOZ A] Vamos revisar o caderno '{}' usando apenas fontes com consentimento registrado.",
                notebook.title
            ));
            for (idx, c) in citations.iter().enumerate() {
                lines.push(format!(
                    "[VOZ B] No trecho {} ({} · {}), a fonte registra: {}",
                    idx + 1,
                    c.source_title,
                    format_citation_locator(c),
                    c.excerpt
                ));
                lines.push(format!(
                    "[VOZ A] Ótimo ponto para revisão ativa com hash verificável {}.",
                    c.content_hash.chars().take(12).collect::<String>()
                ));
            }
            if citations.is_empty() {
                for note in notes.iter().take(3) {
                    lines.push(format!("[VOZ B] Nota '{}': {}", note.title, note.body));
                }
            }
        }
        AudioJobFormat::FlashcardDrill => {
            lines.push(format!(
                "[TREINO] Rodada auditiva de revisão espaçada do caderno '{}'.",
                notebook.title
            ));
            for (idx, c) in citations.iter().enumerate() {
                lines.push(format!(
                    "[PERGUNTA {}] O que estabelece '{}' ({})?",
                    idx + 1,
                    c.source_title,
                    format_citation_locator(c)
                ));
                lines.push(format!("[RESPOSTA {}] {}", idx + 1, c.excerpt));
            }
            for note in notes.iter().take(3) {
                lines.push(format!(
                    "[PERGUNTA NOTA] Qual é o ponto central de '{}'?",
                    note.title
                ));
                lines.push(format!("[RESPOSTA NOTA] {}", note.body));
            }
        }
    }

    let script_text = lines.join("\n");
    let word_count = script_text.split_whitespace().count();
    let estimated_duration_secs = ((word_count as f64 / 2.3).ceil() as i32).max(15);
    let now = Utc::now();

    Ok(StudyAudioJob {
        audio_job_id: Uuid::new_v4(),
        notebook_id: notebook.notebook_id,
        title,
        format: req.format,
        language,
        status: AudioJobStatus::ScriptReady,
        script_text,
        citations,
        estimated_duration_secs,
        uses_external_ai: false,
        created_at: now,
        updated_at: now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::study::models::{
        StudyConsentMetadata, StudyConsentScope, StudyConsentStatus, StudySourceConsent,
        StudySourceConsentScope, StudySourceMetadata, StudySourceOrigin,
    };

    #[test]
    fn chunking_parses_page_and_timestamp_markers_with_deterministic_sha256_hashes() {
        let source_id = Uuid::new_v4();
        let notebook_id = Uuid::new_v4();
        let now = Utc::now();

        let text_chunks = chunk_source_content(
            source_id,
            notebook_id,
            StudySourceKind::PdfExtract,
            "[p.4] Ownership prevents data races at compile time.\n\n[p.5] Borrowing separates shared and mutable access.",
            now,
        );
        assert_eq!(text_chunks.len(), 2);
        assert_eq!(text_chunks[0].page_number, Some(4));
        assert_eq!(text_chunks[0].timestamp_ms, None);
        assert_eq!(text_chunks[0].content_hash.len(), 64);
        assert_eq!(text_chunks[1].page_number, Some(5));
        assert_eq!(
            text_chunks[0].content_hash,
            compute_chunk_hash(source_id, 0, Some(4), None, &text_chunks[0].content)
        );

        let audio_chunks = chunk_source_content(
            source_id,
            notebook_id,
            StudySourceKind::AudioTranscript,
            "[00:15] Spaced repetition schedules reviews right before forgetting.\n[01:05] Lapses reset intervals to one day.",
            now,
        );
        assert_eq!(audio_chunks.len(), 2);
        assert_eq!(audio_chunks[0].timestamp_ms, Some(15_000));
        assert_eq!(audio_chunks[0].page_number, None);
        assert_eq!(audio_chunks[1].timestamp_ms, Some(65_000));
    }

    #[test]
    fn explicit_source_consent_blocks_ai_cloud_until_both_flag_and_scope_granted() {
        let now = Utc::now();
        let blocked_default = StudySourceConsent {
            status: StudyConsentStatus::SelfAuthored,
            scope: StudySourceConsentScope::LocalSynthesisAllowed,
            ai_cloud_consent_explicit: false,
            contains_personal_data: false,
            recorded_at: now,
        };
        assert!(blocked_default.local_retrieval_block_reason().is_none());
        assert!(blocked_default.ai_cloud_block_reason().is_some());

        let blocked_missing_flag = StudySourceConsent {
            status: StudyConsentStatus::ExplicitConsentRecorded,
            scope: StudySourceConsentScope::AiCloudAllowed,
            ai_cloud_consent_explicit: false,
            contains_personal_data: false,
            recorded_at: now,
        };
        assert!(blocked_missing_flag.ai_cloud_block_reason().is_some());

        let allowed = StudySourceConsent {
            status: StudyConsentStatus::ExplicitConsentRecorded,
            scope: StudySourceConsentScope::AiCloudAllowed,
            ai_cloud_consent_explicit: true,
            contains_personal_data: false,
            recorded_at: now,
        };
        assert!(allowed.ai_cloud_block_reason().is_none());

        let revoked = StudySourceConsent {
            status: StudyConsentStatus::Revoked,
            scope: StudySourceConsentScope::AiCloudAllowed,
            ai_cloud_consent_explicit: true,
            contains_personal_data: false,
            recorded_at: now,
        };
        assert!(revoked.local_retrieval_block_reason().is_some());
        assert!(revoked.ai_cloud_block_reason().is_some());
    }

    #[test]
    fn local_dialog_quiz_and_audio_job_produce_verifiable_citations() {
        let now = Utc::now();
        let nb = StudyNotebook {
            notebook_id: Uuid::new_v4(),
            title: "Synthetic Rust Study".to_string(),
            description: "Synthetic notebook".to_string(),
            source: StudySourceMetadata {
                origin: StudySourceOrigin::AuthorOriginal,
                reference: "synthetic://nb/rust".to_string(),
                license: Some("CC0-1.0".to_string()),
            },
            consent: StudyConsentMetadata {
                status: StudyConsentStatus::SelfAuthored,
                scope: StudyConsentScope::LocalSynthesisAllowed,
                contains_personal_data: false,
                recorded_at: now,
            },
            tags: vec!["rust".to_string()],
            created_by: None,
            created_at: now,
            updated_at: now,
        };
        let source_id = Uuid::new_v4();
        let content = "[p.1] Ownership enforces deterministic memory cleanup.\n\n[p.2] PostgreSQL MVCC allows concurrent readers without blocking writers.";
        let chunks = chunk_source_content(
            source_id,
            nb.notebook_id,
            StudySourceKind::PdfExtract,
            content,
            now,
        );
        let source = StudySource {
            source_id,
            notebook_id: nb.notebook_id,
            title: "Synthetic Systems Compendium".to_string(),
            source_kind: StudySourceKind::PdfExtract,
            origin: StudySourceOrigin::AuthorOriginal,
            reference: "synthetic://src/compendium".to_string(),
            license: Some("CC0-1.0".to_string()),
            content: content.to_string(),
            content_hash: sha256_hex(content),
            consent: StudySourceConsent {
                status: StudyConsentStatus::SelfAuthored,
                scope: StudySourceConsentScope::LocalSynthesisAllowed,
                ai_cloud_consent_explicit: false,
                contains_personal_data: false,
                recorded_at: now,
            },
            chunk_count: chunks.len(),
            created_at: now,
            updated_at: now,
        };

        let turn = build_local_dialog_turn(
            nb.notebook_id,
            "How does PostgreSQL MVCC work?",
            std::slice::from_ref(&source),
            &chunks,
            Some(2),
        )
        .expect("dialog turn");
        assert!(!turn.uses_external_ai);
        assert_eq!(turn.citations[0].page_number, Some(2));
        assert_eq!(turn.citations[0].source_id, source_id);
        assert_eq!(turn.citations[0].content_hash.len(), 64);

        let quiz = generate_quiz_locally(
            &nb,
            std::slice::from_ref(&source),
            &chunks,
            &[],
            &CreateQuizRequest {
                title: Some("Synthetic Quiz".to_string()),
                max_questions: Some(2),
            },
        )
        .expect("quiz");
        assert_eq!(quiz.questions.len(), 2);
        assert!(quiz.questions[0].citation.is_some());
        let answers: Vec<usize> = quiz
            .questions
            .iter()
            .map(|q| q.correct_option_index)
            .collect();
        let graded = grade_quiz(&quiz, &answers).expect("graded");
        assert_eq!(graded.score, 2);
        assert_eq!(graded.total, 2);

        let audio = build_study_audio_job_locally(
            &nb,
            &[source],
            &chunks,
            &[],
            &CreateAudioJobRequest {
                title: None,
                format: AudioJobFormat::DialogueDuo,
                language: Some("pt-BR".to_string()),
            },
        )
        .expect("audio job");
        assert!(!audio.uses_external_ai);
        assert_eq!(audio.status, AudioJobStatus::ScriptReady);
        assert!(!audio.citations.is_empty());
        assert!(audio.estimated_duration_secs >= 15);
    }
}
