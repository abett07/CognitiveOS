// CognitiveOS MV3 Background Service Worker (§12, §15)
// Holds the scoped local controller credential inside extension storage only;
// never exposes bearer tokens to web page contexts or content scripts, and never auto-submits.

const DEFAULT_CONTROLLER_URL = "http://127.0.0.1:8787";

async function getAuthConfig() {
  const cfg = await chrome.storage.local.get([
    "controllerUrl",
    "bearerToken",
    "timezone",
    "profileId"
  ]);
  return {
    controllerUrl: (cfg.controllerUrl || DEFAULT_CONTROLLER_URL).replace(/\/+$/, ""),
    bearerToken: cfg.bearerToken || "",
    timezone: cfg.timezone || "America/Chicago",
    profileId: cfg.profileId || ""
  };
}

async function controllerFetch(path, method = "GET", body = null) {
  const { controllerUrl, bearerToken } = await getAuthConfig();
  if (!bearerToken || bearerToken.length < 24) {
    throw new Error("Configure a >=24-byte local controller bearer token in extension settings.");
  }
  const headers = {
    "Authorization": `Bearer ${bearerToken}`,
    "Content-Type": "application/json"
  };
  const resp = await fetch(`${controllerUrl}${path}`, {
    method,
    headers,
    body: body ? JSON.stringify(body) : undefined
  });
  const payload = await resp.json().catch(() => ({}));
  if (!resp.ok) {
    const reason = payload?.error ? JSON.stringify(payload.error) : `HTTP ${resp.status}`;
    throw new Error(reason);
  }
  return payload;
}

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  (async () => {
    if (msg.type === "SAVE_JOB_TO_INBOX") {
      const { timezone } = await getAuthConfig();
      const { job, normalizedKey } = msg.extracted;
      const requestId = `ext-inbox-${normalizedKey}`;
      const result = await controllerFetch("/v1/inbox", "POST", {
        now_ms: Date.now(),
        request: {
          request_id: requestId,
          raw_text: `[${job.company}] ${job.title} (${job.ats_platform})`,
          source: "career_extension",
          scope: "career.inbox",
          url_ref: job.source_url,
          owner_timezone: timezone
        }
      });
      return { ok: true, result };
    }

    if (msg.type === "LIST_PROFILES") {
      const profiles = await controllerFetch("/v1/career/profiles");
      return { ok: true, profiles };
    }

    if (msg.type === "QUEUE_PREPARE_APPLICATION") {
      const { profileId } = await getAuthConfig();
      const selectedProfile = msg.profileId || profileId;
      if (!selectedProfile) {
        throw new Error("Select an owner-imported profile_id first.");
      }
      const { job } = msg.extracted;
      const result = await controllerFetch("/v1/career/prepare", "POST", {
        now_ms: Date.now(),
        profile_id: selectedProfile,
        job,
        start_mock: true
      });
      return { ok: true, result };
    }

    if (msg.type === "FETCH_STATUS") {
      const [health, review] = await Promise.all([
        controllerFetch(`/v1/system/health?now_ms=${Date.now()}`),
        controllerFetch(`/v1/review?now_ms=${Date.now()}`)
      ]);
      return { ok: true, health, review };
    }

    throw new Error(`Unknown extension action: ${msg.type}`);
  })()
    .then(sendResponse)
    .catch((err) => sendResponse({ ok: false, error: String(err.message || err) }));
  return true;
});
