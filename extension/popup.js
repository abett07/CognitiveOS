let currentExtracted = null;

const statusEl = document.getElementById("status");
const summaryEl = document.getElementById("job-summary");
const profileSelect = document.getElementById("profile-select");
const btnInbox = document.getElementById("btn-inbox");
const btnPrepare = document.getElementById("btn-prepare");

function setStatus(text) {
  statusEl.textContent = text;
}

function loadProfiles(savedProfileId) {
  chrome.runtime.sendMessage({ type: "LIST_PROFILES" }, (res) => {
    if (!res?.ok) return;
    profileSelect.innerHTML = "";
    for (const p of res.profiles) {
      const opt = document.createElement("option");
      opt.value = p.profile_id;
      opt.textContent = `${p.full_name || "Owner"} (${p.profile_id.slice(0, 14)})`;
      if (p.profile_id === savedProfileId) opt.selected = true;
      profileSelect.appendChild(opt);
    }
  });
}

document.addEventListener("DOMContentLoaded", async () => {
  const cfg = await chrome.storage.local.get(["controllerUrl", "bearerToken", "profileId"]);
  if (cfg.controllerUrl) document.getElementById("controller-url").value = cfg.controllerUrl;
  if (cfg.bearerToken) document.getElementById("bearer-token").value = cfg.bearerToken;
  if (cfg.bearerToken) loadProfiles(cfg.profileId);
});

document.getElementById("btn-save-cfg").addEventListener("click", async () => {
  const controllerUrl = document.getElementById("controller-url").value.trim();
  const bearerToken = document.getElementById("bearer-token").value.trim();
  const profileId = profileSelect.value || "";
  await chrome.storage.local.set({ controllerUrl, bearerToken, profileId });
  loadProfiles(profileId);
  setStatus("Saved local controller settings.");
});

profileSelect.addEventListener("change", async () => {
  await chrome.storage.local.set({ profileId: profileSelect.value });
});

document.getElementById("btn-extract").addEventListener("click", async () => {
  try {
    const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
    if (!tab?.id) throw new Error("No active tab.");
    const [{ result }] = await chrome.scripting.executeScript({
      target: { tabId: tab.id },
      files: ["extractor.js"]
    });
    currentExtracted = result;
    const { job } = result;
    summaryEl.textContent = `${job.company} — ${job.title} (${job.ats_platform})`;
    btnInbox.disabled = false;
    btnPrepare.disabled = false;
    setStatus("Extracted active job metadata locally.");
  } catch (err) {
    setStatus(`Extraction blocked or failed: ${err.message}`);
  }
});

btnInbox.addEventListener("click", () => {
  if (!currentExtracted) return;
  chrome.runtime.sendMessage({ type: "SAVE_JOB_TO_INBOX", extracted: currentExtracted }, (res) => {
    setStatus(res?.ok ? `Saved to Inbox: ${res.result.inbox_id}` : `Error: ${res?.error}`);
  });
});

btnPrepare.addEventListener("click", () => {
  if (!currentExtracted) return;
  chrome.runtime.sendMessage(
    {
      type: "QUEUE_PREPARE_APPLICATION",
      extracted: currentExtracted,
      profileId: profileSelect.value
    },
    (res) => {
      if (!res?.ok) {
        setStatus(`Error: ${res?.error}`);
        return;
      }
      const snap = res.result.prepared.snapshot;
      const draft = res.result.mock_draft;
      setStatus(
        `Prepared snapshot ${snap.snapshot_id} (resume ${snap.resume.content_sha256.slice(0, 12)}). ` +
          (draft ? `Draft ${draft.id}: ${draft.state}` : "")
      );
    }
  );
});

document.getElementById("btn-status").addEventListener("click", () => {
  chrome.runtime.sendMessage({ type: "FETCH_STATUS" }, (res) => {
    if (!res?.ok) {
      setStatus(`Controller error: ${res?.error}`);
      return;
    }
    const pause = res.health.global_pause_active ? "PAUSED" : "ACTIVE";
    setStatus(`Controller: ${pause} | Pending reviews: ${res.review.items.length}`);
  });
});
