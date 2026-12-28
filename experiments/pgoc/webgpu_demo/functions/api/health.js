// Cloudflare Pages Function: GET /api/health
// Reports service availability and whether the STUDY_RESULTS KV namespace is bound.

export async function onRequestGet({ env }) {
  const kvBound = Boolean(env && env.STUDY_RESULTS && typeof env.STUDY_RESULTS.put === 'function');
  return new Response(
    JSON.stringify({
      ok: true,
      service: 'clearstem-public-eval',
      schema_version: 'clearstem-public-eval-v2',
      study_design_version: 'v2.1',
      supported_schemas: ['clearstem-public-eval-v1', 'clearstem-public-eval-v2'],
      stimuli_version: 'v2',
      session_merge: true,
      kv_bound: kvBound,
    }),
    {
      status: 200,
      headers: {
        'content-type': 'application/json; charset=utf-8',
        'cache-control': 'no-store',
        'access-control-allow-origin': '*',
      },
    }
  );
}
