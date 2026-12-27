// Collet bug-report relay (Cloudflare Worker).
//
// Collet posts a report here; the relay files it with a GitHub App, so no user needs a GitHub
// account or a token. Everything goes to a private repository. If the person asked for a public
// copy, an issue with only the title and text they were shown (and the picture, if they said it
// shows nothing private) is opened in the public repository, and the two stay in step: open or
// closed state and a few labels, nothing else. The relay logs nothing about the sender; the IP
// address is used only for the rate limit.
//
// POST /report       {reportId, title, body, label, screenshot, zip, public?}
//                    screenshot and zip are base64; public is {title, body, picture}
//                    -> {ok: true, public: <address of the public issue or null>}
// GET  /img/<id>.png  the picture of a public issue
// POST /github       GitHub's webhook: keeps a pair of issues in step
//
// Secrets: APP_ID, INSTALLATION_ID, PRIVATE_KEY (the App's .pem), WEBHOOK_SECRET.
// Variables: REPO (private, owner/name), PUBLIC_REPO (owner/name).
// Binding: STORE (KV): which issues belong to a report, and public pictures.

const LABELS = ["bug", "idea", "kernel-limit"];
// The only labels that are copied from one issue of a pair to the other.
const SYNCED_LABELS = [...LABELS, "fixed", "duplicate", "wontfix"];
const MAX_TITLE = 200;
const MAX_BODY = 20000;
const MAX_SCREENSHOT = 12 * 1024 * 1024; // base64 characters
const MAX_ZIP = 36 * 1024 * 1024; // base64 characters, about 27 MB of zip
// The whole request: the largest screenshot, zip and texts, and no more.
const MAX_REQUEST = MAX_SCREENSHOT + MAX_ZIP + 1024 * 1024;
const REPORT_ID = /^[a-z0-9]{8,32}$/;

const cached = new Map();

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const picture = url.pathname.match(/^\/img\/([a-z0-9]{8,32})\.png$/);
    if (picture && request.method === "GET") return showPicture(env, picture[1]);
    if (url.pathname === "/github" && request.method === "POST") return webhook(request, env);
    if (url.pathname !== "/report") return reply(404, { error: "not found" });
    if (request.method !== "POST") return reply(405, { error: "POST only" });

    if (env.LIMITER) {
      const ip = request.headers.get("cf-connecting-ip") || "unknown";
      const { success } = await env.LIMITER.limit({ key: ip });
      if (!success) return reply(429, { error: "Too many reports. Try again in a minute." });
    }

    let report;
    try {
      const text = await limited(request, MAX_REQUEST);
      if (text === null) return reply(413, { error: "The report is too big." });
      report = JSON.parse(text);
    } catch {
      return reply(400, { error: "The report is not JSON." });
    }
    const problem = validate(report);
    if (problem) return reply(400, { error: problem });
    if (report.public && !(env.PUBLIC_REPO && env.STORE)) {
      return reply(503, { error: "Public reports are not set up on the server. Send it privately." });
    }

    try {
      const done = await file(env, report, url.origin);
      return reply(200, { ok: true, public: done.publicUrl ?? null });
    } catch (e) {
      return reply(502, { error: `GitHub refused the report: ${e.message}` });
    }
  },
};

function reply(status, body) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json", "cache-control": "no-store" },
  });
}

// The request's text, or null once it is longer than `max` bytes; the rest is not read.
export async function limited(request, max) {
  if (Number(request.headers.get("content-length")) > max) return null;
  if (!request.body) return "";
  const chunks = [];
  let size = 0;
  for await (const chunk of request.body) {
    size += chunk.byteLength;
    if (size > max) return null;
    chunks.push(chunk);
  }
  return new Blob(chunks).text();
}

export function validate(r) {
  if (!r || typeof r !== "object" || Array.isArray(r)) return "The report is empty.";
  const titled = (t) => typeof t === "string" && t.trim() && t.length <= MAX_TITLE;
  const texted = (t) => typeof t === "string" && t.length <= MAX_BODY;
  if (!titled(r.title)) return "The title is missing or too long.";
  if (!texted(r.body)) return "The text is missing or too long.";
  if (!LABELS.includes(r.label)) return "Unknown kind of report.";
  // Older builds of Collet send no id.
  if (r.reportId !== undefined && !REPORT_ID.test(r.reportId)) return "The report's id is malformed.";
  for (const [name, max] of [["screenshot", MAX_SCREENSHOT], ["zip", MAX_ZIP]]) {
    const v = r[name];
    if (typeof v !== "string" || v.length === 0 || v.length > max) return `The ${name} is missing or too big.`;
    if (v.length % 4 !== 0 || !/^[A-Za-z0-9+/]+={0,2}$/.test(v)) return `The ${name} is not base64.`;
  }
  if (r.public !== undefined) {
    const p = r.public;
    if (!p || typeof p !== "object" || !r.reportId) return "The public copy is malformed.";
    if (!titled(p.title) || !texted(p.body) || typeof p.picture !== "boolean") return "The public copy is malformed.";
    // A public picture is served to anyone as a PNG, so it has to be one.
    if (p.picture && !r.screenshot.startsWith("iVBORw0KGgo")) return "The picture is not a PNG.";
  }
  return null;
}

// What a sender wrote, made harmless as issue text: anyone may post here, so it must not
// notify people or teams, or carry HTML into the issue page. A zero-width space after `@`
// stops GitHub reading a mention.
export function inert(text) {
  return text.replace(/@(?=[A-Za-z0-9])/g, "@\u200b").replace(/</g, "&lt;");
}

// Files the report. Sending the same report id again carries on where the last try stopped, so
// an interrupted upload never makes a second issue.
async function file(env, r, origin) {
  const id = r.reportId ?? crypto.randomUUID().replace(/-/g, "");
  const key = `report:${id}`;
  const done = (env.STORE && (await env.STORE.get(key, "json"))) || {};
  const save = () => env.STORE && env.STORE.put(key, JSON.stringify(done));
  const token = await installationToken(env, env.REPO, { contents: "write", issues: "write" });

  if (!done.private) {
    const dir = `reports/${new Date().toISOString().slice(0, 7)}/${id}`;
    const shot = await commit(env, token, `${dir}/screenshot.png`, r.screenshot, id);
    const zip = await commit(env, token, `${dir}/report.zip`, r.zip, id);
    done.body = `${inert(r.body)}\n\n![screenshot](${shot}?raw=true)\n\n[report.zip (project files, details)](${zip})\n\nReport ID: ${id}`;
    const issue = await github(token, "POST", `/repos/${env.REPO}/issues`, {
      title: inert(r.title),
      body: done.body,
      labels: [r.label],
    });
    done.private = issue.number;
    await save();
  }

  if (r.public && !done.public) {
    let body = `${inert(r.public.body)}\n\nReported from Collet. Report ID: ${id}`;
    if (r.public.picture) {
      await env.STORE.put(`picture:${id}`, fromBase64(r.screenshot));
      body += `\n\n![screenshot](${origin}/img/${id}.png)`;
    }
    const publicToken = await installationToken(env, env.PUBLIC_REPO, { issues: "write" });
    const issue = await github(publicToken, "POST", `/repos/${env.PUBLIC_REPO}/issues`, {
      title: inert(r.public.title),
      body,
      labels: [r.label],
    });
    done.public = issue.number;
    done.publicUrl = issue.html_url;
    await save();
  }

  // The private issue points at the public one, never the other way round.
  if (done.public && !done.linked) {
    await github(token, "PATCH", `/repos/${env.REPO}/issues/${done.private}`, {
      body: `${done.body}\n\nPublic copy: ${done.publicUrl}\n<!-- collet-public:${done.public} -->`,
    });
    done.linked = true;
    await save();
  }
  return done;
}

// Commits a file and returns its page. A file left by an earlier try is kept as it is.
async function commit(env, token, path, content, id) {
  const at = `/repos/${env.REPO}/contents/${path}`;
  try {
    const made = await github(token, "PUT", at, { message: `report ${id}`, content });
    return made.content.html_url;
  } catch (e) {
    if (!e.message.startsWith("422")) throw e;
    return (await github(token, "GET", at)).html_url;
  }
}

async function showPicture(env, id) {
  const bytes = env.STORE && (await env.STORE.get(`picture:${id}`, "arrayBuffer"));
  if (!bytes) return reply(404, { error: "not found" });
  return new Response(bytes, {
    headers: {
      "content-type": "image/png",
      "x-content-type-options": "nosniff",
      "cache-control": "public, max-age=86400",
    },
  });
}

async function webhook(request, env) {
  if (!env.WEBHOOK_SECRET) return reply(503, { error: "no webhook secret" });
  const raw = await request.text();
  if (!(await signed(env.WEBHOOK_SECRET, raw, request.headers.get("x-hub-signature-256")))) {
    return reply(401, { error: "bad signature" });
  }
  if (request.headers.get("x-github-event") !== "issues") return reply(200, { ok: true });
  try {
    await mirror(env, JSON.parse(raw));
  } catch (e) {
    return reply(502, { error: e.message });
  }
  return reply(200, { ok: true });
}

export async function signed(secret, raw, header) {
  if (!header || !/^sha256=[0-9a-f]{64}$/.test(header)) return false;
  const enc = new TextEncoder();
  const key = await crypto.subtle.importKey("raw", enc.encode(secret), { name: "HMAC", hash: "SHA-256" }, false, ["verify"]);
  const bytes = Uint8Array.from(header.slice(7).match(/../g), (h) => parseInt(h, 16));
  return crypto.subtle.verify("HMAC", key, bytes, enc.encode(raw));
}

// Copies a change of state or of a synced label to the other issue of the pair. Titles, texts
// and comments are never copied.
export async function mirror(env, event) {
  const { action, issue, label, repository, sender } = event;
  // Our own changes come back as events; acting on them would go round for ever.
  if (!issue || !sender || sender.type === "Bot") return;
  const state = action === "closed" || action === "reopened";
  const labelled = (action === "labeled" || action === "unlabeled") && SYNCED_LABELS.includes(label?.name);
  if (!state && !labelled) return;

  const here = repository.full_name.toLowerCase();
  let repo;
  let number;
  if (here === env.REPO.toLowerCase()) {
    repo = env.PUBLIC_REPO;
    number = issue.body?.match(/<!-- collet-public:(\d+) -->/)?.[1];
  } else if (here === env.PUBLIC_REPO.toLowerCase()) {
    // Anyone can write a report id in an issue: only the pair the relay made counts.
    const id = issue.body?.match(/Report ID: ([a-z0-9]{8,32})/)?.[1];
    const done = id && (await env.STORE.get(`report:${id}`, "json"));
    repo = env.REPO;
    number = done && done.public === issue.number ? done.private : undefined;
  }
  if (!number) return;

  const permissions = { issues: "write" };
  const token = await installationToken(env, repo, permissions);
  const at = `/repos/${repo}/issues/${number}`;
  if (state) {
    const change = { state: action === "closed" ? "closed" : "open" };
    if (action === "closed" && issue.state_reason) change.state_reason = issue.state_reason;
    await github(token, "PATCH", at, change);
  } else if (action === "labeled") {
    await github(token, "POST", `${at}/labels`, { labels: [label.name] });
  } else {
    try {
      await github(token, "DELETE", `${at}/labels/${encodeURIComponent(label.name)}`);
    } catch (e) {
      if (!e.message.startsWith("404")) throw e;
    }
  }
}

function fromBase64(text) {
  return Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
}

async function github(token, method, path, body) {
  const response = await fetch(`https://api.github.com${path}`, {
    method,
    headers: {
      authorization: `Bearer ${token}`,
      accept: "application/vnd.github+json",
      "user-agent": "collet-report-relay",
      "content-type": "application/json",
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();
  let value = {};
  try {
    value = JSON.parse(text);
  } catch {}
  if (!response.ok) throw new Error(`${response.status} ${value.message || ""}`.trim());
  return value;
}

// A token for one repository with only what the step needs.
async function installationToken(env, repo, permissions) {
  const now = Math.floor(Date.now() / 1000);
  const key = `${env.INSTALLATION_ID} ${repo} ${Object.keys(permissions)}`;
  const kept = cached.get(key);
  if (kept && kept.until > now + 60) return kept.token;
  const jwt = await appJwt(env, now);
  const value = await github(jwt, "POST", `/app/installations/${env.INSTALLATION_ID}/access_tokens`, {
    repositories: [repo.split("/")[1]],
    permissions,
  });
  cached.set(key, { token: value.token, until: Math.floor(Date.parse(value.expires_at) / 1000) });
  return value.token;
}

export async function appJwt(env, now) {
  const enc = (o) => b64url(new TextEncoder().encode(JSON.stringify(o)));
  const head = enc({ alg: "RS256", typ: "JWT" });
  const claims = enc({ iat: now - 60, exp: now + 540, iss: String(env.APP_ID) });
  const key = await crypto.subtle.importKey(
    "pkcs8",
    pkcs8(env.PRIVATE_KEY),
    { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" },
    false,
    ["sign"],
  );
  const signature = await crypto.subtle.sign("RSASSA-PKCS1-v1_5", key, new TextEncoder().encode(`${head}.${claims}`));
  return `${head}.${claims}.${b64url(new Uint8Array(signature))}`;
}

function b64url(bytes) {
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

// GitHub gives the key as PKCS#1 ("BEGIN RSA PRIVATE KEY"); WebCrypto wants PKCS#8.
export function pkcs8(pem) {
  const pkcs1 = /RSA PRIVATE KEY/.test(pem);
  const der = Uint8Array.from(
    atob(pem.replace(/-----[^-]+-----/g, "").replace(/\s+/g, "")),
    (c) => c.charCodeAt(0),
  );
  if (!pkcs1) return der;
  const len = (n) => (n < 128 ? [n] : n < 256 ? [0x81, n] : [0x82, n >> 8, n & 255]);
  const octet = [0x04, ...len(der.length)];
  const algorithm = [0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00];
  const inner = [0x02, 0x01, 0x00, ...algorithm, ...octet];
  const total = inner.length + der.length;
  return Uint8Array.from([0x30, ...len(total), ...inner, ...der]);
}
