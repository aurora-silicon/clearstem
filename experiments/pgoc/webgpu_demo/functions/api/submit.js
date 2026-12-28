// Cloudflare Pages Function: POST /api/submit
// Accepts strictly anonymized typography study sessions (v1 & v2 schemas) and stores them in KV (env.STUDY_RESULTS).
// Privacy & safety guarantees:
//   - Never inspects or persists IP addresses, cookies, Authorization headers, or raw User-Agent strings.
//   - Only persists validated enum/numeric display metadata, timing, randomized trial responses,
//     and bounded qualitative attribution (max 3 reasons per question, <=240 char sanitized custom text).
//   - Backward-compatible with clearstem-public-eval-v1 while supporting clearstem-public-eval-v2.
//   - Gracefully returns HTTP 202 (stored: false) when STUDY_RESULTS KV is not yet bound.

const MAX_BODY_BYTES = 128 * 1024;
const ALLOWED_SCHEMAS = new Set(['clearstem-public-eval-v1', 'clearstem-public-eval-v2']);
const ALLOWED_DESIGN_VERSIONS = new Set(['v1', 'v2.0', 'v2.1', 'v2.2', 'v3.0']);
const ALLOWED_STIMULI_VERSIONS = new Set(['v1', 'v2', 'v3']);
const ALLOWED_PHASES = new Set(['primary', 'followup', 'extended']);
const ALLOWED_LAYOUTS = new Set(['vertical_stack', 'side_by_side', 'unknown']);
const ALLOWED_FOLLOWUP_STATUS = new Set(['not_offered', 'skipped_intro', 'abandoned_mid', 'completed']);
const PHASE_RANK = { primary: 1, extended: 2, followup: 3 };
const FOLLOWUP_STATUS_RANK = { not_offered: 0, skipped_intro: 1, abandoned_mid: 2, completed: 3 };
const ALLOWED_OS = new Set(['macos', 'windows', 'linux', 'ios', 'android', 'other']);
const ALLOWED_BROWSER = new Set(['safari', 'chrome', 'firefox', 'edge', 'other']);
const ALLOWED_ARMS = new Set(['stock', 'auto', 'v2', 'tie']);
const ALLOWED_PRIOR_ARMS = new Set(['', 'stock', 'auto', 'v2', 'tie']);
const ALLOWED_SIDES = new Set(['A', 'B', 'tie']);
const ALLOWED_ROLES = new Set(['general_reader', 'type_designer', 'designer_dev', 'unspecified']);
const ALLOWED_INPUT_METHODS = new Set(['card_tap', 'button', 'keyboard', 'unknown']);
const ALLOWED_NOTES = new Set([
  '',
  'natural_weight',
  'cleaner_counters',
  'balanced_strokes',
  'easier_to_read',
  'legibility_diverged',
]);
const ALLOWED_INSPECTION_CLASSES = new Set([
  'native_3x_mobile',
  'native_3x_desktop',
  'native_2x_desktop',
  'native_1x_desktop',
  'mobile_lowres_inspection',
  'cross_scale_inspection',
  'unspecified',
]);
const ALLOWED_PREFERRED_REASONS = new Set([
  'better_weight',
  'sharper_edges',
  'smoother_rendering',
  'easier_to_read',
  'clearer_characters',
  'better_fine_detail',
  'more_comfortable',
  'better_aesthetics',
  'not_sure',
  'no_meaningful_diff',
]);
const ALLOWED_REJECTED_REASONS = new Set([
  'too_thin_light',
  'too_heavy_dark',
  'too_soft_blurry',
  'too_harsh_jagged',
  'harder_to_read',
  'muddier_characters',
  'lost_fine_detail',
  'less_comfortable',
  'not_sure',
  'no_meaningful_diff',
]);

const MAX_REASONS_PER_QUESTION = 3;
const MAX_CUSTOM_TEXT_CHARS = 240;
const MAX_FOLLOWUPS = 8;

function jsonResponse(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      'content-type': 'application/json; charset=utf-8',
      'cache-control': 'no-store',
      'access-control-allow-origin': '*',
      'access-control-allow-methods': 'POST, OPTIONS',
      'access-control-allow-headers': 'content-type',
    },
  });
}

export async function onRequestOptions() {
  return new Response(null, {
    status: 204,
    headers: {
      'access-control-allow-origin': '*',
      'access-control-allow-methods': 'POST, OPTIONS',
      'access-control-allow-headers': 'content-type',
      'access-control-max-age': '86400',
    },
  });
}

function sanitizeString(val, maxLen = 64) {
  if (typeof val !== 'string') return '';
  return val.replace(/[^\w\-.,:/ ]+/g, '').slice(0, maxLen);
}

function sanitizeCustomText(val, maxChars = MAX_CUSTOM_TEXT_CHARS) {
  if (typeof val !== 'string') return '';
  // Strip control characters and angle brackets, normalize whitespace, cap Unicode codepoints.
  const cleaned = val
    .replace(/[\u0000-\u001f\u007f<>]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
  return Array.from(cleaned).slice(0, maxChars).join('');
}

function sanitizeReasonList(arr, allowedSet, maxItems) {
  if (!Array.isArray(arr)) return [];
  const out = [];
  const seen = new Set();
  for (const item of arr) {
    if (typeof item !== 'string') continue;
    if (!allowedSet.has(item) || seen.has(item)) continue;
    seen.add(item);
    out.push(item);
    if (out.length >= maxItems) break;
  }
  return out;
}

function clampNum(val, min, max, fallback = 0) {
  const n = Number(val);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, n));
}

export function validateAndSanitize(raw) {
  if (!raw || typeof raw !== 'object') {
    return { error: 'Payload must be a JSON object.' };
  }
  if (!ALLOWED_SCHEMAS.has(raw.schema_version)) {
    return {
      error: `Unsupported schema_version; expected one of ${Array.from(ALLOWED_SCHEMAS).join(', ')}.`,
    };
  }
  const schemaVersion = raw.schema_version;
  const isV2 = schemaVersion === 'clearstem-public-eval-v2';

  const sessionId = sanitizeString(raw.session_id, 64);
  if (!sessionId || sessionId.length < 8) {
    return { error: 'Invalid or missing session_id.' };
  }
  if (!Array.isArray(raw.trials) || raw.trials.length === 0 || raw.trials.length > 150) {
    return { error: 'trials must be a non-empty array of at most 150 items.' };
  }

  const stimuliVersion = ALLOWED_STIMULI_VERSIONS.has(raw.stimuli_version)
    ? raw.stimuli_version
    : isV2
    ? 'v2'
    : 'v1';
  const studyDesignVersion = ALLOWED_DESIGN_VERSIONS.has(raw.study_design_version)
    ? raw.study_design_version
    : isV2
    ? 'v2.0'
    : 'v1';
  const submissionPhase = ALLOWED_PHASES.has(raw.submission_phase) ? raw.submission_phase : 'primary';
  const layoutOrientation = ALLOWED_LAYOUTS.has(raw.layout_orientation)
    ? raw.layout_orientation
    : 'unknown';
  const followupStatus = ALLOWED_FOLLOWUP_STATUS.has(raw.followup_status)
    ? raw.followup_status
    : 'not_offered';
  const followupOfferedCount = Math.round(clampNum(raw.followup_offered_count, 0, MAX_FOLLOWUPS, 0));

  const clientIn = raw.client && typeof raw.client === 'object' ? raw.client : {};
  const osFamily = ALLOWED_OS.has(clientIn.os_family) ? clientIn.os_family : 'other';
  const browserFamily = ALLOWED_BROWSER.has(clientIn.browser_family) ? clientIn.browser_family : 'other';
  const dpr = Math.round(clampNum(clientIn.dpr, 0.5, 6.0, 1.0) * 1000) / 1000;

  const client = {
    os_family: osFamily,
    browser_family: browserFamily,
    dpr,
    is_integer_dpr: Math.abs(dpr - Math.round(dpr)) < 0.01,
    is_mobile_3x: Boolean(clientIn.is_mobile_3x),
    viewport_w: Math.round(clampNum(clientIn.viewport_w, 0, 16384, 0)),
    viewport_h: Math.round(clampNum(clientIn.viewport_h, 0, 16384, 0)),
    screen_w: Math.round(clampNum(clientIn.screen_w, 0, 16384, 0)),
    screen_h: Math.round(clampNum(clientIn.screen_h, 0, 16384, 0)),
    display_mode: sanitizeString(clientIn.display_mode || 'native', 32),
  };

  const prefsIn = raw.preferences && typeof raw.preferences === 'object' ? raw.preferences : {};
  const preferences = {
    language_filter: sanitizeString(prefsIn.language_filter || 'all', 32),
    scale_filter: sanitizeString(prefsIn.scale_filter || 'auto', 32),
    theme_filter: sanitizeString(prefsIn.theme_filter || 'both', 32),
  };

  const profileIn = raw.profile && typeof raw.profile === 'object' ? raw.profile : {};
  const primaryLanguages = Array.isArray(profileIn.primary_languages)
    ? profileIn.primary_languages
        .slice(0, 6)
        .map((s) => sanitizeString(s, 24))
        .filter(Boolean)
    : [];
  const role = ALLOWED_ROLES.has(profileIn.role) ? profileIn.role : 'unspecified';

  const trials = [];
  for (let i = 0; i < raw.trials.length; i++) {
    const t = raw.trials[i];
    if (!t || typeof t !== 'object') {
      return { error: `Invalid trial at index ${i}.` };
    }
    const leftArm = ALLOWED_ARMS.has(t.left_arm) && t.left_arm !== 'tie' ? t.left_arm : null;
    const rightArm = ALLOWED_ARMS.has(t.right_arm) && t.right_arm !== 'tie' ? t.right_arm : null;
    const pickSide = ALLOWED_SIDES.has(t.pick_side) ? t.pick_side : null;
    const pickArm = ALLOWED_ARMS.has(t.pick_arm) ? t.pick_arm : null;
    if (!leftArm || !rightArm || !pickSide || !pickArm) {
      return { error: `Invalid arm or pick value at trial ${i}.` };
    }
    const noteTag = ALLOWED_NOTES.has(t.note_tag || '') ? t.note_tag || '' : '';
    const inspectionClass = ALLOWED_INSPECTION_CLASSES.has(t.inspection_class || '')
      ? t.inspection_class
      : 'unspecified';
    const trialStimVer = ALLOWED_STIMULI_VERSIONS.has(t.stimuli_version)
      ? t.stimuli_version
      : stimuliVersion;
    const priorPickArm = ALLOWED_PRIOR_ARMS.has(t.prior_pick_arm || '') ? t.prior_pick_arm || '' : '';
    const inputMethod = ALLOWED_INPUT_METHODS.has(t.input_method) ? t.input_method : 'unknown';

    const trialObj = {
      trial_idx: Math.round(clampNum(t.trial_idx, 0, 1000, i)),
      cell_id: sanitizeString(t.cell_id, 64),
      language: sanitizeString(t.language, 24),
      typeface: sanitizeString(t.typeface, 24),
      scale: sanitizeString(t.scale, 16),
      ppem: Math.round(clampNum(t.ppem, 6, 144, 14)),
      logical_px: Math.round(clampNum(t.logical_px, 4, 144, 14) * 10) / 10,
      inspection_class: inspectionClass,
      stimuli_version: trialStimVer,
      used_loupe: Boolean(t.used_loupe),
      theme: t.theme === 'dark' ? 'dark' : 'light',
      pair_type: sanitizeString(t.pair_type, 32),
      left_arm: leftArm,
      right_arm: rightArm,
      pick_side: pickSide,
      pick_arm: pickArm,
      note_tag: noteTag,
      response_ms: Math.round(clampNum(t.response_ms, 0, 600000, 0)),
    };

    if (
      isV2 ||
      t.hidden_ms !== undefined ||
      t.loupe_active_ms !== undefined ||
      t.decision_changed !== undefined ||
      t.is_repeat_check !== undefined ||
      t.is_identical_control !== undefined
    ) {
      trialObj.hidden_ms = Math.round(clampNum(t.hidden_ms, 0, 3600000, 0));
      trialObj.loupe_toggles = Math.round(clampNum(t.loupe_toggles, 0, 200, 0));
      trialObj.loupe_active_ms = Math.round(clampNum(t.loupe_active_ms, 0, 600000, 0));
      trialObj.was_undone_and_revisited = Boolean(t.was_undone_and_revisited);
      trialObj.decision_changed = Boolean(t.decision_changed);
      trialObj.prior_pick_arm = priorPickArm;
      trialObj.input_method = inputMethod;
      trialObj.is_repeat_check = Boolean(t.is_repeat_check);
      trialObj.has_repeat_check = Boolean(t.has_repeat_check);
      trialObj.is_identical_control = Boolean(t.is_identical_control);
      trialObj.repeat_group_id = sanitizeString(t.repeat_group_id || '', 96);
    }

    trials.push(trialObj);
  }

  const timingIn = raw.timing && typeof raw.timing === 'object' ? raw.timing : null;
  const timing = timingIn
    ? {
        total_active_session_ms: Math.round(clampNum(timingIn.total_active_session_ms, 0, 7200000, 0)),
        trials_active_ms: Math.round(clampNum(timingIn.trials_active_ms, 0, 7200000, 0)),
        followup_active_ms: Math.round(clampNum(timingIn.followup_active_ms, 0, 3600000, 0)),
        excluded_hidden_ms: Math.round(clampNum(timingIn.excluded_hidden_ms, 0, 86400000, 0)),
        undo_count: Math.round(clampNum(timingIn.undo_count, 0, 500, 0)),
        changed_decision_count: Math.round(clampNum(timingIn.changed_decision_count, 0, 500, 0)),
        loupe_trial_count: Math.round(clampNum(timingIn.loupe_trial_count, 0, 150, 0)),
        loupe_total_active_ms: Math.round(clampNum(timingIn.loupe_total_active_ms, 0, 3600000, 0)),
      }
    : undefined;

  const followupsIn = Array.isArray(raw.qualitative_followups) ? raw.qualitative_followups : [];
  const qualitativeFollowups = [];
  for (let i = 0; i < Math.min(followupsIn.length, MAX_FOLLOWUPS); i++) {
    const f = followupsIn[i];
    if (!f || typeof f !== 'object') continue;
    const prefArm = ALLOWED_ARMS.has(f.preferred_arm) ? f.preferred_arm : null;
    const rejArm = ALLOWED_ARMS.has(f.rejected_arm) ? f.rejected_arm : null;
    if (!prefArm || !rejArm) continue;
    qualitativeFollowups.push({
      trial_idx: Math.round(clampNum(f.trial_idx, 0, 1000, 0)),
      cell_id: sanitizeString(f.cell_id, 64),
      language: sanitizeString(f.language, 24),
      typeface: sanitizeString(f.typeface, 24),
      scale: sanitizeString(f.scale, 16),
      ppem: Math.round(clampNum(f.ppem, 6, 144, 14)),
      theme: f.theme === 'dark' ? 'dark' : 'light',
      pair_type: sanitizeString(f.pair_type, 32),
      preferred_arm: prefArm,
      rejected_arm: rejArm,
      preferred_reasons: sanitizeReasonList(f.preferred_reasons, ALLOWED_PREFERRED_REASONS, MAX_REASONS_PER_QUESTION),
      rejected_reasons: sanitizeReasonList(f.rejected_reasons, ALLOWED_REJECTED_REASONS, MAX_REASONS_PER_QUESTION),
      custom_text: sanitizeCustomText(f.custom_text, MAX_CUSTOM_TEXT_CHARS),
      pref_reason_order: sanitizeReasonList(f.pref_reason_order, ALLOWED_PREFERRED_REASONS, 12),
      rej_reason_order: sanitizeReasonList(f.rej_reason_order, ALLOWED_REJECTED_REASONS, 12),
      active_ms: Math.round(clampNum(f.active_ms, 0, 600000, 0)),
    });
  }

  const nowIso = new Date().toISOString();
  const record = {
    schema_version: schemaVersion,
    study_design_version: studyDesignVersion,
    stimuli_version: stimuliVersion,
    submission_phase: submissionPhase,
    phases_seen: [submissionPhase],
    session_id: sessionId,
    first_submitted_at: nowIso,
    submitted_at: nowIso,
    updated_at: nowIso,
    completed: Boolean(raw.completed),
    planned_trials: Math.round(clampNum(raw.planned_trials, 1, 150, trials.length)),
    layout_orientation: layoutOrientation,
    followup_offered_count: followupOfferedCount,
    followup_status: followupStatus,
    client,
    preferences,
    profile: {
      primary_languages: primaryLanguages,
      role,
    },
    trials,
  };

  if (timing) record.timing = timing;
  if (isV2 || qualitativeFollowups.length > 0) {
    record.qualitative_followups = qualitativeFollowups;
  }

  return { record };
}

export function mergeSessionRecords(existing, incoming) {
  if (!existing || typeof existing !== 'object') return incoming;
  const exPhases = Array.isArray(existing.phases_seen)
    ? existing.phases_seen
    : existing.submission_phase
    ? [existing.submission_phase]
    : [];
  const inPhases = Array.isArray(incoming.phases_seen)
    ? incoming.phases_seen
    : incoming.submission_phase
    ? [incoming.submission_phase]
    : [];
  const phasesSeen = Array.from(new Set([...exPhases, ...inPhases]));

  const exPhase = existing.submission_phase || 'primary';
  const inPhase = incoming.submission_phase || 'primary';
  const mergedPhase = (PHASE_RANK[inPhase] || 0) >= (PHASE_RANK[exPhase] || 0) ? inPhase : exPhase;

  const exTrials = Array.isArray(existing.trials) ? existing.trials : [];
  const inTrials = Array.isArray(incoming.trials) ? incoming.trials : [];
  const mergedTrials = inTrials.length >= exTrials.length ? inTrials : exTrials;

  const exFu = Array.isArray(existing.qualitative_followups) ? existing.qualitative_followups : [];
  const inFu = Array.isArray(incoming.qualitative_followups) ? incoming.qualitative_followups : [];
  let mergedFu = inFu.length >= exFu.length ? inFu : exFu;
  if (exFu.length > 0 && inFu.length > 0) {
    const byIdx = new Map();
    for (const item of exFu) byIdx.set(item.trial_idx, item);
    for (const item of inFu) byIdx.set(item.trial_idx, item);
    mergedFu = Array.from(byIdx.values()).slice(0, MAX_FOLLOWUPS);
  }

  const exStatus = ALLOWED_FOLLOWUP_STATUS.has(existing.followup_status)
    ? existing.followup_status
    : 'not_offered';
  const inStatus = ALLOWED_FOLLOWUP_STATUS.has(incoming.followup_status)
    ? incoming.followup_status
    : 'not_offered';
  const mergedFuStatus =
    (FOLLOWUP_STATUS_RANK[inStatus] || 0) >= (FOLLOWUP_STATUS_RANK[exStatus] || 0)
      ? inStatus
      : exStatus;

  const exTiming = existing.timing && typeof existing.timing === 'object' ? existing.timing : null;
  const inTiming = incoming.timing && typeof incoming.timing === 'object' ? incoming.timing : null;
  let mergedTiming;
  if (exTiming || inTiming) {
    const a = exTiming || {};
    const b = inTiming || {};
    mergedTiming = {
      total_active_session_ms: Math.max(a.total_active_session_ms || 0, b.total_active_session_ms || 0),
      trials_active_ms: Math.max(a.trials_active_ms || 0, b.trials_active_ms || 0),
      followup_active_ms: Math.max(a.followup_active_ms || 0, b.followup_active_ms || 0),
      excluded_hidden_ms: Math.max(a.excluded_hidden_ms || 0, b.excluded_hidden_ms || 0),
      undo_count: Math.max(a.undo_count || 0, b.undo_count || 0),
      changed_decision_count: Math.max(a.changed_decision_count || 0, b.changed_decision_count || 0),
      loupe_trial_count: Math.max(a.loupe_trial_count || 0, b.loupe_trial_count || 0),
      loupe_total_active_ms: Math.max(a.loupe_total_active_ms || 0, b.loupe_total_active_ms || 0),
    };
  }

  const merged = {
    ...existing,
    ...incoming,
    submission_phase: mergedPhase,
    phases_seen: phasesSeen,
    first_submitted_at: existing.first_submitted_at || existing.submitted_at || incoming.submitted_at,
    submitted_at: incoming.submitted_at,
    updated_at: incoming.submitted_at,
    completed: Boolean(existing.completed || incoming.completed),
    planned_trials: Math.max(existing.planned_trials || 0, incoming.planned_trials || 0),
    followup_offered_count: Math.max(
      existing.followup_offered_count || 0,
      incoming.followup_offered_count || 0
    ),
    followup_status: mergedFuStatus,
    trials: mergedTrials,
  };
  if (mergedTiming) merged.timing = mergedTiming;
  if (merged.schema_version === 'clearstem-public-eval-v2' || mergedFu.length > 0) {
    merged.qualitative_followups = mergedFu;
  }
  return merged;
}

export async function onRequestPost({ request, env }) {
  const contentLength = Number(request.headers.get('content-length') || 0);
  if (contentLength > MAX_BODY_BYTES) {
    return jsonResponse({ ok: false, error: 'Payload exceeds 128 KiB limit.' }, 413);
  }

  let text;
  try {
    text = await request.text();
  } catch {
    return jsonResponse({ ok: false, error: 'Unable to read request body.' }, 400);
  }
  if (text.length > MAX_BODY_BYTES) {
    return jsonResponse({ ok: false, error: 'Payload exceeds 128 KiB limit.' }, 413);
  }

  let parsed;
  try {
    parsed = JSON.parse(text);
  } catch {
    return jsonResponse({ ok: false, error: 'Invalid JSON.' }, 400);
  }

  const { record, error } = validateAndSanitize(parsed);
  if (error) {
    return jsonResponse({ ok: false, error }, 400);
  }

  const kv = env && env.STUDY_RESULTS;
  if (!kv || typeof kv.put !== 'function') {
    return jsonResponse(
      {
        ok: true,
        stored: false,
        storage: 'kv_unbound',
        session_id: record.session_id,
        message: 'Cloudflare KV namespace STUDY_RESULTS is not bound yet; session kept locally in browser.',
      },
      202
    );
  }

  // Deterministic per-session key so primary, extended (+12), and qualitative follow-up
  // submissions from the same session merge into a single record instead of being double-counted.
  const key = `session:${record.session_id}`;
  let existing = null;
  if (typeof kv.get === 'function') {
    try {
      existing = await kv.get(key, 'json');
    } catch {
      existing = null;
    }
  }
  const finalRecord = existing ? mergeSessionRecords(existing, record) : record;
  const nRepeatChecks = finalRecord.trials.filter((t) => Boolean(t.is_repeat_check)).length;
  const nIdenticalControls = finalRecord.trials.filter((t) => Boolean(t.is_identical_control)).length;
  const nPrimaryTrials = finalRecord.trials.length - nRepeatChecks - nIdenticalControls;

  try {
    await kv.put(key, JSON.stringify(finalRecord), {
      metadata: {
        first_submitted_at: finalRecord.first_submitted_at,
        submitted_at: finalRecord.submitted_at,
        schema_version: finalRecord.schema_version,
        study_design_version: finalRecord.study_design_version,
        stimuli_version: finalRecord.stimuli_version,
        phase: finalRecord.submission_phase,
        phases_seen: (finalRecord.phases_seen || []).join(','),
        followup_status: finalRecord.followup_status || 'not_offered',
        os: finalRecord.client.os_family,
        dpr: finalRecord.client.dpr,
        role: finalRecord.profile.role,
        n_trials: finalRecord.trials.length,
        n_primary_trials: nPrimaryTrials,
        n_repeat_checks: nRepeatChecks,
        n_identical_controls: nIdenticalControls,
        n_followups: (finalRecord.qualitative_followups || []).length,
        completed: finalRecord.completed,
      },
    });
  } catch (err) {
    return jsonResponse(
      {
        ok: false,
        stored: false,
        error: 'Failed to persist session to KV.',
      },
      500
    );
  }

  return jsonResponse(
    {
      ok: true,
      stored: true,
      merged: Boolean(existing),
      storage: 'cloudflare_kv',
      session_id: finalRecord.session_id,
      schema_version: finalRecord.schema_version,
      study_design_version: finalRecord.study_design_version,
      stimuli_version: finalRecord.stimuli_version,
      phase: finalRecord.submission_phase,
      phases_seen: finalRecord.phases_seen,
      key,
      n_trials: finalRecord.trials.length,
      n_primary_trials: nPrimaryTrials,
      n_repeat_checks: nRepeatChecks,
      n_identical_controls: nIdenticalControls,
      n_followups: (finalRecord.qualitative_followups || []).length,
    },
    existing ? 200 : 201
  );
}
