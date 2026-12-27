/**
 * Clearstem Anonymous Telemetry (Umami — https://umami.djdev.me)
 *
 * Strictly anonymous, cookie-free event telemetry:
 *  - Zero PII, zero typed text contents, zero custom font filenames.
 *  - No-ops silently until UMAMI_WEBSITE_ID is configured (or on localhost/file:).
 *  - Queues early events fired before script.js finishes loading.
 */
(function initClearstemTelemetry() {
  const UMAMI_HOST = 'https://umami.djdev.me';
  const UMAMI_SCRIPT_URL = `${UMAMI_HOST}/script.js`;
  const UMAMI_WEBSITE_ID = ''; // Set Umami Website UUID here when ready

  const websiteId =
    (typeof window !== 'undefined' && window.CLEARSTEM_UMAMI_ID) || UMAMI_WEBSITE_ID;
  const host = typeof location !== 'undefined' ? location.hostname : '';
  const proto = typeof location !== 'undefined' ? location.protocol : '';
  const isLocal =
    proto === 'file:' ||
    host === 'localhost' ||
    host === '127.0.0.1' ||
    host === '[::1]';

  const enabled = Boolean(websiteId && !isLocal);
  const queue = [];
  const timers = new Map();
  let loaded = false;

  function sanitize(data) {
    if (!data || typeof data !== 'object') return undefined;
    const out = {};
    for (const [k, v] of Object.entries(data)) {
      if (v === undefined || v === null) continue;
      if (typeof v === 'string') out[k] = v.slice(0, 120);
      else if (typeof v === 'number' && Number.isFinite(v)) out[k] = v;
      else if (typeof v === 'boolean') out[k] = v;
    }
    return Object.keys(out).length ? out : undefined;
  }

  function flush() {
    if (!window.umami || typeof window.umami.track !== 'function') return;
    loaded = true;
    while (queue.length > 0) {
      const item = queue.shift();
      try {
        if (item.data) window.umami.track(item.name, item.data);
        else window.umami.track(item.name);
      } catch (_) {}
    }
  }

  function track(name, data) {
    if (!enabled || !name) return;
    const clean = sanitize(data);
    try {
      if (window.umami && typeof window.umami.track === 'function') {
        if (clean) window.umami.track(name, clean);
        else window.umami.track(name);
      } else if (!loaded && queue.length < 40) {
        queue.push({ name, data: clean });
      }
    } catch (_) {}
  }

  function trackDebounced(key, name, data, waitMs = 600) {
    if (!enabled) return;
    if (timers.has(key)) clearTimeout(timers.get(key));
    timers.set(
      key,
      setTimeout(() => {
        timers.delete(key);
        track(name, data);
      }, waitMs)
    );
  }

  if (enabled && typeof document !== 'undefined') {
    try {
      const existing = document.querySelector(`script[src="${UMAMI_SCRIPT_URL}"]`);
      if (existing) {
        existing.addEventListener('load', flush, { once: true });
        flush();
      } else {
        const s = document.createElement('script');
        s.defer = true;
        s.src = UMAMI_SCRIPT_URL;
        s.dataset.websiteId = websiteId;
        s.addEventListener('load', flush, { once: true });
        document.head.appendChild(s);
      }
    } catch (_) {}
  }

  if (typeof window !== 'undefined') {
    window.ClearstemTelemetry = {
      track,
      trackDebounced,
      isEnabled: () => enabled,
      config: { host: UMAMI_HOST, scriptUrl: UMAMI_SCRIPT_URL, websiteId },
    };
  }
})();
