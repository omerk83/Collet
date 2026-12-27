import test from "node:test";
import assert from "node:assert/strict";
import { generateKeyPairSync, createVerify, createHmac } from "node:crypto";
import relay, { appJwt, inert, limited, pkcs8, validate } from "../src/index.js";

const good = { title: "t", body: "b", label: "bug", screenshot: "cG5n", zip: "emlw" };

test("validate accepts a report and rejects bad ones", () => {
  assert.equal(validate(good), null);
  assert.match(validate({ ...good, label: "spam" }), /kind/);
  assert.match(validate({ ...good, title: "" }), /title/);
  assert.match(validate({ ...good, zip: "not base64!" }), /base64/);
  assert.match(validate({ ...good, screenshot: "" }), /screenshot/);
  assert.match(validate({ ...good, title: "x".repeat(201) }), /title/);
});

test("a PKCS#1 key is wrapped so WebCrypto signs a JWT that verifies", async () => {
  const { privateKey, publicKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const pem = privateKey.export({ type: "pkcs1", format: "pem" });
  assert.ok(pkcs8(pem).length > 1000);
  const jwt = await appJwt({ APP_ID: 6299031, PRIVATE_KEY: pem }, 1_800_000_000);
  const [h, c, s] = jwt.split(".");
  assert.equal(JSON.parse(Buffer.from(c, "base64url")).iss, "6299031");
  const ok = createVerify("RSA-SHA256").update(`${h}.${c}`).verify(publicKey, Buffer.from(s, "base64url"));
  assert.ok(ok);
});

function store() {
  const map = new Map();
  return {
    map,
    get: async (key, type) => (map.has(key) ? (type === "json" ? JSON.parse(map.get(key)) : map.get(key)) : null),
    put: async (key, value) => void map.set(key, value),
  };
}

function setup() {
  const { privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const env = {
    APP_ID: "1",
    INSTALLATION_ID: "2",
    REPO: "me/reports",
    PUBLIC_REPO: "me/Collet",
    PRIVATE_KEY: privateKey.export({ type: "pkcs8", format: "pem" }),
    WEBHOOK_SECRET: "hook",
    STORE: store(),
    LIMITER: { limit: async () => ({ success: true }) },
  };
  const calls = [];
  const fail = new Set();
  globalThis.fetch = async (url, init) => {
    const path = new URL(url).pathname;
    calls.push({ path, method: init.method, body: init.body && JSON.parse(init.body) });
    if (fail.has(`${init.method} ${path}`)) return new Response('{"message":"down"}', { status: 500 });
    let answer = {};
    if (path.endsWith("/access_tokens")) answer = { token: "inst-token", expires_at: "2099-01-01T00:00:00Z" };
    else if (path.includes("/contents/")) answer = { content: { html_url: `https://github.com/me/reports/blob/main${path.split("/contents")[1]}` } };
    else if (path === "/repos/me/reports/issues") answer = { number: 9, html_url: "https://github.com/me/reports/issues/9" };
    else if (path === "/repos/me/Collet/issues") answer = { number: 41, html_url: "https://github.com/me/Collet/issues/41" };
    return new Response(JSON.stringify(answer), { status: 200 });
  };
  const send = (report) =>
    relay.fetch(new Request("https://relay.example/report", { method: "POST", body: JSON.stringify(report) }), env);
  const made = () => calls.filter((c) => c.method === "POST" && c.path.endsWith("/issues"));
  return { env, calls, fail, send, made };
}

const shared = { ...good, reportId: "abcdef0123456789", public: { title: "pub", body: "words", picture: false } };

test("a private report is filed as two files and an issue, and nothing goes public", async () => {
  const { send, calls, made } = setup();
  const response = await send(good);
  assert.equal(response.status, 200);
  assert.deepEqual(await response.json(), { ok: true, public: null });
  assert.equal(calls.filter((c) => c.method === "PUT").length, 2);
  assert.deepEqual(made().map((c) => c.path), ["/repos/me/reports/issues"]);
});

test("a shared report makes a linked pair; the public one has only what was shown", async () => {
  const { send, calls, made, env } = setup();
  const response = await send(shared);
  assert.deepEqual(await response.json(), { ok: true, public: "https://github.com/me/Collet/issues/41" });
  const [, open] = made();
  assert.equal(open.path, "/repos/me/Collet/issues");
  assert.equal(open.body.title, "pub");
  assert.equal(open.body.body, "words\n\nReported from Collet. Report ID: abcdef0123456789");
  assert.equal(env.STORE.map.has("picture:abcdef0123456789"), false);
  const link = calls.find((c) => c.method === "PATCH");
  assert.equal(link.path, "/repos/me/reports/issues/9");
  assert.match(link.body.body, /<!-- collet-public:41 -->/);
});

test("the picture is public only when the person said so", async () => {
  const { send, made, env } = setup();
  const png = Buffer.from("\x89PNG\r\n\x1a\n", "latin1");
  await send({ ...shared, screenshot: png.toString("base64"), public: { ...shared.public, picture: true } });
  assert.match(made()[1].body.body, /https:\/\/relay\.example\/img\/abcdef0123456789\.png/);
  const picture = await relay.fetch(new Request("https://relay.example/img/abcdef0123456789.png"), env);
  assert.equal(picture.headers.get("content-type"), "image/png");
  assert.deepEqual(Buffer.from(await picture.arrayBuffer()), png);
  const other = await relay.fetch(new Request("https://relay.example/img/00000000.png"), env);
  assert.equal(other.status, 404);
});

test("sending again after a failure makes no second issue", async () => {
  const { send, fail, made } = setup();
  fail.add("POST /repos/me/Collet/issues");
  assert.equal((await send(shared)).status, 502);
  fail.clear();
  assert.equal((await send(shared)).status, 200);
  assert.equal((await send(shared)).status, 200);
  assert.equal(made().filter((c) => c.path === "/repos/me/reports/issues").length, 1);
  assert.equal(made().filter((c) => c.path === "/repos/me/Collet/issues").length, 2, "one failed, one made");
});

function hook(env, event, secret = "hook") {
  const raw = JSON.stringify(event);
  const signature = `sha256=${createHmac("sha256", secret).update(raw).digest("hex")}`;
  return relay.fetch(
    new Request("https://relay.example/github", {
      method: "POST",
      body: raw,
      headers: { "x-hub-signature-256": signature, "x-github-event": "issues" },
    }),
    env,
  );
}

const person = { type: "User" };

test("closing either issue of a pair closes the other, and only state and labels travel", async () => {
  const { send, calls, env } = setup();
  await send(shared);
  const changes = () => calls.filter((c) => c.method === "PATCH" && c.body.state);
  await hook(env, {
    action: "closed",
    sender: person,
    repository: { full_name: "me/reports" },
    issue: { number: 9, state_reason: "completed", title: "secret", body: "secret <!-- collet-public:41 -->" },
  });
  assert.deepEqual(changes().at(-1), { path: "/repos/me/Collet/issues/41", method: "PATCH", body: { state: "closed", state_reason: "completed" } });
  await hook(env, {
    action: "reopened",
    sender: person,
    repository: { full_name: "me/Collet" },
    issue: { number: 41, body: "Report ID: abcdef0123456789" },
  });
  assert.deepEqual(changes().at(-1).path, "/repos/me/reports/issues/9");
  assert.deepEqual(changes().at(-1).body, { state: "open" });
});

test("strangers' issues, private labels, bots and bad signatures change nothing", async () => {
  const { send, calls, env } = setup();
  await send(shared);
  const before = calls.length;
  const forged = { action: "closed", sender: person, repository: { full_name: "me/Collet" }, issue: { number: 77, body: "Report ID: abcdef0123456789" } };
  await hook(env, forged);
  const mine = { ...forged, issue: { number: 41, body: "Report ID: abcdef0123456789" } };
  await hook(env, { ...mine, sender: { type: "Bot" } });
  await hook(env, { ...mine, action: "labeled", label: { name: "customer-acme" } });
  await hook(env, { ...mine, action: "edited" });
  assert.equal((await hook(env, mine, "wrong")).status, 401);
  assert.equal(calls.length, before);
});

test("the rate limit answers 429 before anything is read", async () => {
  const response = await relay.fetch(
    new Request("https://relay.example/report", { method: "POST", body: "{}" }),
    { LIMITER: { limit: async () => ({ success: false }) } },
  );
  assert.equal(response.status, 429);
});

test("only POST /report is served", async () => {
  assert.equal((await relay.fetch(new Request("https://r/x"), {})).status, 404);
  assert.equal((await relay.fetch(new Request("https://r/report"), {})).status, 405);
});

test("what a sender writes cannot mention anyone or carry HTML", async () => {
  assert.equal(inert("hi @everyone <script> a@b"), "hi @\u200beveryone &lt;script> a@\u200bb");
  const { send, made } = setup();
  await send({ ...shared, public: { title: "@team", body: "@me <img>", picture: false } });
  const [, open] = made();
  assert.equal(open.body.title, "@\u200bteam");
  assert.match(open.body.body, /^@\u200bme &lt;img>/);
});

test("oversized and malformed requests are refused", async () => {
  const post = (body) => new Request("https://relay.example/report", { method: "POST", body });
  assert.equal(await limited(post("abcdef"), 5), null);
  assert.equal(await limited(post("abc"), 5), "abc");
  assert.match(validate([1]), /empty/);
  assert.match(validate({ ...good, zip: "abc" }), /base64/);
  const picture = { ...shared, public: { ...shared.public, picture: true } };
  assert.match(validate(picture), /PNG/);
});
