// Cloudflare Pages Function: POST /api/submit
// Accepts strictly anonymized typography study sessions and stores them in KV (env.STUDY_RESULTS).
// Privacy guarantees:
//   - Never inspects or persists IP addresses, cookies, Authorization headers, or raw User-Agent strings.
//   - Only persists validated enum/numeric display metadata and randomized trial responses.
//   - Gracefully returns HTTP 202 (stored: false) when STUDY_RESULTS KV is not yet bound.

const MAX_BODY_BYTES = 64 * 1024;
const ALLOWED_SCHEMA = 'clearstem-public-eval-v1';
const ALLOWED_OS = new Set(['macos', 'windows', 'linux', 'ios', 'android', 'other']);
const ALLOWED_BROWSER = new Set(['safari', 'chrome', 'firefox', 'edge', 'other']);
const ALLOWED_ARMS = new Set(['stock', 'auto', 'v2', 'tie']);
const ALLOWED_SIDES = new Set(['A', 'B', 'tie']);
const ALLOWED_ROLES = new Set(['general_reader', 'type_designer', 'designer_dev', 'unspecified']);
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

function clampNum(val, min, max, fallback = 0) {
  const n = Number(val);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, n));
}

function validateAndSanitize(raw) {
  if (!raw || typeof raw !== 'object') {
    return { error: 'Payload must be a JSON object.' };
  }
  if (raw.schema_version !== ALLOWED_SCHEMA) {
    return { error: `Unsupported schema_version; expected ${ALLOWED_SCHEMA}.` };
  }
  const sessionId = sanitizeString(raw.session_id, 64);
  if (!sessionId || sessionId.length < 8) {
    return { error: 'Invalid or missing session_id.' };
  }
  if (!Array.isArray(raw.trials) || raw.trials.length === 0 || raw.trials.length > 120) {
    return { error: 'trials must be a non-empty array of at most 120 items.' };
  }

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
    const noteTag = ALLOWED_NOTES.has(t.note_tag || '') ? (t.note_tag || '') : '';
    const inspectionClass = ALLOWED_INSPECTION_CLASSES.has(t.inspection_class || '')
      ? t.inspection_class
      : 'unspecified';
    trials.push({
      trial_idx: Math.round(clampNum(t.trial_idx, 0, 1000, i)),
      cell_id: sanitizeString(t.cell_id, 48),
      language: sanitizeString(t.language, 24),
      typeface: sanitizeString(t.typeface, 24),
      scale: sanitizeString(t.scale, 16),
      ppem: Math.round(clampNum(t.ppem, 6, 144, 14)),
      logical_px: Math.round(clampNum(t.logical_px, 4, 144, 14) * 10) / 10,
      inspection_class: inspectionClass,
      used_loupe: Boolean(t.used_loupe),
      theme: t.theme === 'dark' ? 'dark' : 'light',
      pair_type: sanitizeString(t.pair_type, 32),
      left_arm: leftArm,
      right_arm: rightArm,
      pick_side: pickSide,
      pick_arm: pickArm,
      note_tag: noteTag,
      response_ms: Math.round(clampNum(t.response_ms, 0, 600000, 0)),
    });
  }

  return {
    record: {
      schema_version: ALLOWED_SCHEMA,
      session_id: sessionId,
      submitted_at: new Date().toISOString(),
      completed: Boolean(raw.completed),
      planned_trials: Math.round(clampNum(raw.planned_trials, 1, 120, trials.length)),
      client,
      preferences,
      profile: {
        primary_languages: primaryLanguages,
        role,
      },
      trials,
    },
  };
}

export async function onRequestPost({ request, env }) {
  const contentLength = Number(request.headers.get('content-length') || 0);
  if (contentLength > MAX_BODY_BYTES) {
    return jsonResponse({ ok: false, error: 'Payload exceeds 64 KiB limit.' }, 413);
  }

  let text;
  try {
    text = await request.text();
  } catch {
    return jsonResponse({ ok: false, error: 'Unable to read request body.' }, 400);
  }
  if (text.length > MAX_BODY_BYTES) {
    return jsonResponse({ ok: false, error: 'Payload exceeds 64 KiB limit.' }, 413);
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

  const ts = record.submitted_at.replace(/[:.]/g, '-');
  const key = `session:${ts}:${record.session_id}`;
  try {
    await kv.put(key, JSON.stringify(record), {
      metadata: {
        submitted_at: record.submitted_at,
        os: record.client.os_family,
        dpr: record.client.dpr,
        role: record.profile.role,
        n_trials: record.trials.length,
        completed: record.completed,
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
      storage: 'cloudflare_kv',
      session_id: record.session_id,
      key,
      n_trials: record.trials.length,
    },
    201
  );
}
