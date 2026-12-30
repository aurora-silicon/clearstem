# Deploying Clearstem Public Playground & Blind Study to Cloudflare Pages (`clearstem.djdev.me`)

This directory (`experiments/pgoc/webgpu_demo/`) is staged to `mini:~/clearstem-pages/` and includes:

- Static WebGPU Playground (`index.html`, `app.js`, `webgpu_engine.js`, `shaders.wgsl`, `clearstem_wasm.wasm`, `fonts/`, `refs/`)
- Neutral **Public 3-Way Blind Study** (`public_blind_study.html`) — self-contained, cross-platform (macOS/Linux/Windows, native 1×/2×/3× DPR), with automatic anonymized submission
- All preserved historical blind studies (`autoneed_v2_blind_study.html`, `need_aware_blind_study.html`, `retina_2x_blind_study.html`, `blind_study.html`)
- Cloudflare Pages Functions (`functions/api/submit.js` and `functions/api/health.js`) for frictionless anonymized session collection via Cloudflare KV (`STUDY_RESULTS`)

## 1. Authenticate Wrangler on `mini`

```bash
ssh mini
wrangler login
wrangler whoami
```

## 2. Create the KV Namespace (one-time)

```bash
wrangler kv namespace create STUDY_RESULTS
```

Note the returned KV namespace `id`, then bind it in the Cloudflare Dashboard:
- **Workers & Pages → `clearstem` → Settings → Functions → KV namespace bindings**
  - Variable name: `STUDY_RESULTS`
  - KV namespace: select the newly created `STUDY_RESULTS`

*(If deployed before binding KV, the site still works cleanly: `/api/submit` returns HTTP `202` with `storage: "kv_unbound"` and the browser preserves sessions locally until KV is bound.)*

## 3. Deploy to Cloudflare Pages

```bash
wrangler pages deploy ~/clearstem-pages --project-name clearstem --branch main
```

Attach custom domain `clearstem.djdev.me` under **Workers & Pages → `clearstem` → Custom domains** if not already attached.

## 4. Verify Live Endpoints

```bash
curl -s https://clearstem.djdev.me/api/health
# Expected: {"ok":true,"service":"clearstem-public-eval","schema_version":"clearstem-public-eval-v1","kv_bound":true}
```

Shareable URLs for participants:
- Direct neutral study (zero Clearstem branding before completion): `https://clearstem.djdev.me/public_blind_study.html`
- Full WebGPU playground opened on the study tab: `https://clearstem.djdev.me/?tab=blind`

## 5. Export Collected Sessions for Analysis

```bash
# List and export all stored anonymized sessions from KV into a JSONL file:
mkdir -p ./collected_sessions
wrangler kv key list --namespace-id <STUDY_RESULTS_ID> --prefix "session:" \
  | python3 -c 'import json,sys; [print(k["name"]) for k in json.load(sys.stdin)]' \
  | while read -r key; do
      wrangler kv key get --namespace-id <STUDY_RESULTS_ID> "$key" >> ./collected_sessions/sessions.jsonl
      printf "\n" >> ./collected_sessions/sessions.jsonl
    done

# Run participant-level statistical analysis:
python3 experiments/pgoc/human_eval/analyze_sessions.py ./collected_sessions/sessions.jsonl
```
