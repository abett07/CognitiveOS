// On-demand activeTab job metadata extractor (§12).
// Injected only when the owner clicks Extract inside the popup on an authorized page.
// Emits the exact `JobPosting` contract expected by `POST /v1/career/prepare`.
// Receives zero credentials and transmits zero background browsing telemetry.

(() => {
  const url = window.location.href;
  const host = window.location.hostname.toLowerCase();
  const metaContent = (name) => {
    const el = document.querySelector(`meta[name="${name}"]`);
    return el && el.content ? el.content.trim() : "";
  };

  let ats_platform = metaContent("cognitive-ats-platform");
  if (!ats_platform) {
    if (host.includes("greenhouse.io")) ats_platform = "greenhouse";
    else if (host.includes("lever.co")) ats_platform = "lever";
    else if (host.includes("ashbyhq.com")) ats_platform = "ashby";
    else ats_platform = "generic";
  }

  const textOf = (selectors) => {
    for (const sel of selectors) {
      const el = document.querySelector(sel);
      if (el && el.textContent && el.textContent.trim()) {
        return el.textContent.trim();
      }
    }
    return "";
  };

  const title =
    textOf(["h1.app-title", ".posting-headline h2", "h1"]) || document.title || "Untitled Role";
  const company =
    textOf([".company-name", "[data-testid='company-name']"]) || host.split(".")[0];
  const source_url = metaContent("cognitive-source-url") || url;
  const ats_job_id =
    metaContent("cognitive-ats-job-id") ||
    url.split("?")[0].split("/").filter(Boolean).pop() ||
    "unknown-job";
  const location = metaContent("cognitive-location") || "Unspecified";
  const skillsRaw = metaContent("cognitive-required-skills");
  const required_skills = skillsRaw
    ? skillsRaw.split("|").map((s) => s.trim()).filter(Boolean)
    : [];
  const description =
    textOf([".job-description", "#content", ".posting-page", "main", "article"])
      .replace(/\s+/g, " ")
      .slice(0, 12000);

  const captcha_present = Boolean(
    document.querySelector('[data-captcha="true"], .g-recaptcha, .h-captcha, [data-sitekey]')
  );
  const mfa_required = Boolean(document.querySelector('[data-mfa="true"]'));

  const labels = new Map();
  document.querySelectorAll("label[for]").forEach((lbl) => {
    labels.set(lbl.getAttribute("for"), (lbl.textContent || "").trim());
  });

  const fields = [];
  document.querySelectorAll("input[data-semantic], select[data-semantic]").forEach((el) => {
    const field_id = el.id || el.name;
    const semantic = el.getAttribute("data-semantic");
    if (!field_id || !semantic) return;
    fields.push({
      field_id,
      label: labels.get(field_id) || field_id,
      semantic,
      required: el.hasAttribute("required"),
      sensitive: el.getAttribute("data-sensitive") === "true"
    });
  });

  const normalizedKey = `${ats_platform}:${ats_job_id}:${company}:${title}`
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .slice(0, 96);

  return {
    normalizedKey,
    job: {
      ats_platform,
      ats_job_id,
      company,
      title,
      source_url,
      location,
      required_skills,
      description,
      captcha_present,
      mfa_required,
      fields
    }
  };
})();
